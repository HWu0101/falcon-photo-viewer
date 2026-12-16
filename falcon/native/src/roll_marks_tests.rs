//! Marking in the roll (`roll_marks.rs`, `library_marks.rs`; stage 5, part A): the real key ladder and pointer on a
//! roll tile, the folder's own review data through the real manager, the badge from the receipt, Undo and Redo. A
//! child module of `roll_view_tests.rs` (its window and helpers). The roll here walks REAL generated folders in the
//! temp folder, so the manager can read and write their review files; every folder holds photos of the same names.
//! The printable-key handler is `main.rs`'s closure, which the rig never installs: the rows install the same binding
//! lookup and held-key rule and call the same entry (`roll_view::mark_key`), and a source row pins `keyboard.rs`'s arm.
//! Each row names the edit that makes it fail.
use super::*;
use super::open::{click, hold, in_window, mouse};
use crate::{
    library_marks, roll_open,
    roll_keys::Current,
    roll_view::MarkAsk,
    support::{TestWriter, SELECTION_FILE},
    tick::NotifEntry,
};
use std::{cell::RefCell, fs, path::PathBuf};

/// Real folders under one root: `shoots` folders of `per` photos (`p000000`, ...), listed by this lister.
struct Real {
    root: PathBuf,
    shoots: Vec<String>,
    per: usize,
    /// The photo of a row in a folder: a JPEG ([`Real::jpeg`]), or the kind a row of `roll_turns_tests.rs` asks for.
    shot: fn(&Path, usize) -> Shot,
}
impl Real {
    /// A JPEG photo (`pNNNNNN.jpg`).
    fn jpeg(path: &Path, i: usize) -> Shot {
        Shot {
            id: i, name: format!("p{i:06}"), has_raw: false, has_jpg: true, raw: None,
            jpg: Some(path.join(format!("p{i:06}.jpg"))), kind: SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
        }
    }
    fn new(shoots: &[&str], per: usize) -> Arc<Self> {
        Self::with(shoots, per, Self::jpeg)
    }
    fn with(shoots: &[&str], per: usize, shot: fn(&Path, usize) -> Shot) -> Arc<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("falcon-b5roll-{}-{stamp}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        for s in shoots {
            fs::create_dir_all(root.join(s)).unwrap();
        }
        Arc::new(Self { root, shoots: shoots.iter().map(|s| s.to_string()).collect(), per, shot })
    }
    fn saved(&self, shoot: &str) -> Option<crate::review_peek::ReviewSnapshot> {
        let bytes = fs::read(crate::support::review_write_target(&self.root.join(shoot))).ok()?;
        Some(crate::support::parse_selection(&bytes).unwrap().into())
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
            scan: FolderScan {
                shots: (0..shots).map(|i| (self.shot)(path, i)).collect(),
                appledouble: 0, metadata: BTreeMap::new(), enumerate_ms: 0, headers_ms: 0, finish_ms: 0,
                header_reads: 0, readers: 1, changed_sources: HashSet::new(),
            },
            subdirs: if top {
                self.shoots.iter().map(|n| SubDir { name: n.as_str().into(), link: false, attrs: 0, st_flags: 0, dev: None }).collect()
            } else { Vec::new() },
            markers: vec![false],
        })
    }
}

type View = Rc<RefCell<RollView>>;
type Asked = Rc<RefCell<Vec<usize>>>;

/// The window's marking pieces, as `main.rs` wires them: the manager (no photo view list of these folders), the act
/// counter and the photo view's history, the roll with its click, keys, hover and corner badges, the printable-key
/// handler's Library arm, and Ctrl+Z / Ctrl+Y.
struct Rig {
    app: ui::MainWindow,
    tree: Arc<Real>,
    view: View,
    asked: Asked,
    notices: Rc<RefCell<Vec<NotifEntry>>>,
    writer: TestWriter,
    _saving: Rc<RefCell<crate::library_saving::LibrarySaving>>,
    _keep: (Rc<Cell<u64>>, Rc<RefCell<crate::support::UndoRedo>>),
}
impl Rig {
    fn new(shoots: &[&str], per: usize) -> Self {
        Self::over(Real::new(shoots, per))
    }
    /// The rig over a tree of real folders already made.
    fn over(tree: Arc<Real>) -> Self {
        let photos = tree.shoots.len() * tree.per;
        let lister = tree.clone();
        Self::over_with(tree, photos, move |root, w, s| {
            RollModel::start(lister.clone(), root, app_walk_config(), w, s)
        })
    }
    fn over_with(tree: Arc<Real>, photos: usize, start: impl Fn(PathBuf, crate::roll_layout::Viewport, CellSize) -> io::Result<RollModel> + 'static) -> Self {
        let rig = Self::wired(tree, start);
        library(&rig.app, true);
        rig.until(photos);
        rig
    }
    fn wired(tree: Arc<Real>, start: impl Fn(PathBuf, crate::roll_layout::Viewport, CellSize) -> io::Result<RollModel> + 'static) -> Self {
        let app = boot(1280.0, 800.0);
        let table = Rc::new(crate::folder_table::FolderTable::new());
        table.land_open("X:/elsewhere", false);
        let store = Rc::new(crate::review_store::ReviewStore::new(table.clone()));
        store.install(Arc::new(crate::identity::ShotIndex::first(0)), Vec::new(), Vec::new());
        let list = Arc::new(Mutex::new(crate::identity::LiveList::new(Arc::new(Vec::new()), Arc::new(crate::identity::ShotIndex::first(0)))));
        let shots = list.clone();
        let saving = crate::library_persistence::bind(Rc::new(Cell::new(0)), table, list, store.clone(), Rc::new(|| {}));
        let keep = (Rc::new(Cell::new(0)), Rc::new(RefCell::new(crate::support::UndoRedo::default())));
        library_marks::bind(&keep.0, &keep.1);
        let view: View = Rc::new(RefCell::new(RollView::with(&app, Box::new(start), None)));
        let asked = Asked::default();
        let a = asked.clone();
        let open = roll_open::wire(&app, &view, Box::new(move |_, rank| { a.borrow_mut().push(rank); Ok(true) }));
        crate::roll_keys::wire(&app, &view, open);
        crate::roll_view::wire_hover(&app, &view);
        let notices = Rc::new(RefCell::new(Vec::new()));
        crate::roll_view::wire_marks(&app, &view, notices.clone());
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
        Self { app, tree, view, asked, notices, writer: TestWriter::new(), _saving: saving, _keep: keep }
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
        let end = Instant::now() + Duration::from_secs(60);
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
    /// The marks byte the picture draws for the photo of `rank` (the shown snapshot's record).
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
    fn key(&self, text: &str) {
        self.app.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.into() });
        self.app.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text: text.into() });
        flush();
    }
    fn ctrl(&self, letter: &str, shift: bool) {
        hold(&self.app, slint::platform::Key::Control, true);
        if shift { hold(&self.app, slint::platform::Key::Shift, true); }
        self.key(letter);
        if shift { hold(&self.app, slint::platform::Key::Shift, false); }
        hold(&self.app, slint::platform::Key::Control, false);
        flush();
    }
    fn save(&self) {
        crate::library_persistence::sessions().unwrap().borrow_mut().flush_all(|dir, bytes| self.writer.enqueue(dir, bytes));
        self.writer.run(0);
    }
    /// The middle of a point of the tile of `rank`, `dx`/`dy` from its upper left corner (layout px), in the window.
    fn at(&self, rank: usize, dx: f64, dy: f64) -> (f32, f32) {
        let t = self.shown().layout.tile_rect(rank).expect("a tile");
        in_window(&self.app, &self.view, t.x + dx, t.y + dy)
    }
    fn width(&self, rank: usize) -> f64 {
        self.shown().layout.tile_rect(rank).expect("a tile").w
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        library(&self.app, false);
        self.view.borrow_mut().frame(&self.app, None);
    }
}

/// Time the warmed flag-key handler and badge update, excluding test event dispatch and badge checks.
#[test]
#[ignore = "explicit paired single-photo marking measurement"]
fn measure_one_outlined_photo_mark_key() {
    let label = std::process::id().to_string();
    let rig = Rig::new(&[&label], 24);
    rig.outline(0);
    let mut samples = Vec::with_capacity(256);
    for press in 0..272 {
        let start = Instant::now();
        let marked = crate::roll_view::mark_key(&rig.app, &rig.view, MarkAsk::Flag, &rig.notices);
        let elapsed = start.elapsed();
        assert_eq!(marked.unwrap().changed.len(), 1);
        assert_eq!(rig.bits(0), if press % 2 == 0 { 8 } else { 0 });
        if press >= 16 {
            samples.push(elapsed);
        }
    }
    samples.sort_unstable();
    let median_us = (samples[127].as_secs_f64() + samples[128].as_secs_f64()) * 500_000.0;
    println!("MARK56-SINGLE median_us={median_us:.3}");
}

/// THE KEYS ON THE OUTLINED PHOTO, through the real key ladder: P flags the photo in ITS folder's review file (the
/// same-named photo of the other folder untouched) and the picture's byte follows from the receipt; Ctrl+Z takes it
/// back; Ctrl+Y re-applies; a digit rates, the same digit again clears (the reference's same-key-clear setting, read
/// through its own function); a held digit (the system's repeat) marks once; X rejects (the flag goes); U unmarks.
///
/// FALSIFIERS: main_window.slint, the Library arm: drop the `key-typed` line (nothing marks) or the Ctrl+Z line (the
/// flag stays); `roll_marks.rs`, `marked`: drop `node.record.edit_marks` (the byte stays 0); `Ask::marks`: `Flag(true)`
/// always (a second P does not unflag); `library_marks::record`: return before pushing (Ctrl+Z does nothing).
#[test]
fn roll_mark_keys_mark_the_outlined_photo_in_its_own_folder_and_ctrl_z_takes_it_back() {
    let rig = Rig::new(&["a", "b"], 6);
    let rank = rig.rank_of("a", 0);
    rig.outline(rank);
    rig.key("p");
    assert_eq!(rig.bits(rank), 8, "the picture's byte: flagged, from the receipt");
    rig.save();
    assert!(rig.tree.saved("a").unwrap().photos["p000000"].flag, "flagged in its own folder");
    assert!(rig.tree.saved("b").is_none(), "the same-named photo of the other folder is untouched");
    rig.ctrl("z", false);
    assert_eq!(rig.bits(rank), 0, "Ctrl+Z took it back");
    rig.save();
    assert!(!rig.tree.saved("a").unwrap().photos.get("p000000").is_some_and(|s| s.flag));
    rig.ctrl("y", false);
    assert_eq!(rig.bits(rank), 8, "Ctrl+Y re-applied it");
    rig.app.set_same_key_clear(true);
    rig.key("3");
    assert_eq!(rig.bits(rank), 8 | 3);
    rig.app.window().dispatch_event(slint::platform::WindowEvent::KeyPressRepeated { text: "3".into() });
    flush();
    assert_eq!(rig.bits(rank), 8 | 3, "a held digit marks once (the repeat is ignored)");
    rig.key("3");
    assert_eq!(rig.bits(rank), 8, "the same digit again clears, by the setting");
    rig.key("x");
    assert_eq!(rig.bits(rank), 16, "reject: the flag goes");
    rig.key("u");
    assert_eq!(rig.bits(rank), 0, "unmark");
    rig.ctrl("z", false);
    assert_eq!(rig.bits(rank), 16, "one Undo puts the reject back");
    assert_eq!(rig.asked.borrow().len(), 0, "no key opened a photo");
}

/// P15: THE OUTLINED TILE NOT IN VIEW. After the wheel took the roll away from the outline, a mark key brings the tile
/// into view (the roll moves just enough, as an arrow key does) and does not mark; the next press marks.
///
/// FALSIFIERS: `roll_marks.rs`, `key_target`: drop the `just_enough` test (the first press marks, the roll stays).
#[test]
fn a_mark_key_first_brings_an_outlined_tile_out_of_view_into_view() {
    let rig = Rig::new(&["a", "b", "c"], 40);
    rig.outline(0);
    for _ in 0..40 {
        wheel(&rig.app, -120.0, i_slint_core::input::TouchPhase::Cancelled);
        rig.frame();
    }
    let pos = rig.view.borrow().pos(&rig.app);
    assert!(pos > 400.0, "the roll was moved away from the first row ({pos})");
    rig.key("p");
    assert_eq!(rig.bits(0), 0, "not marked: the tile was not in view");
    let after = rig.view.borrow().pos(&rig.app);
    assert!(after < pos, "the roll came back to the outlined tile");
    rig.key("p");
    assert_eq!(rig.bits(0), 8, "the next press marks");
}

/// THE CORNER BADGES (rows 6 and 7): over a hovered tile the overlay's badges show; a click on the reject badge marks
/// THAT tile's photo, the outline stays and nothing opens; a click on the flag badge flags it (the reject goes); a
/// click elsewhere on the tile still opens it (NV8 A). Undo of that one photo's mark moves the outline to it (P4).
///
/// FALSIFIERS: roll.slint: drop the `badge-under > 0` press arm (the click opens the photo); swap the two badges'
/// numbers; `roll_marks.rs`, `badge_target`: use the outlined photo (the wrong tile is marked); `focus`: drop the
/// `current` write (the outline stays after Ctrl+Z).
#[test]
fn a_click_on_a_corner_badge_marks_that_tile_and_opens_nothing() {
    let rig = Rig::new(&["a", "b"], 6);
    rig.outline(0);
    let rank = rig.rank_of("b", 2);
    let w = rig.width(rank);
    let middle = rig.at(rank, w / 2.0, 30.0);
    mouse(&rig.app, middle.0, middle.1, None);
    assert!(rig.app.get_roll_hover_on(), "the tile is hovered");
    let reject = rig.at(rank, w - 4.0 - 9.0, 4.0 + 9.0);
    click(&rig.app, reject);
    assert_eq!(rig.bits(rank), 16, "the reject badge rejected the hovered tile's photo");
    assert!(rig.app.get_roll_hover_reject(), "the overlay's badge follows the receipt");
    assert_eq!(rig.asked.borrow().len(), 0, "the click on the badge opened nothing");
    assert_eq!(rig.current(), Some(0), "the outline stays");
    let flag = rig.at(rank, w - 4.0 - 18.0 - 4.0 - 9.0, 4.0 + 9.0);
    click(&rig.app, flag);
    assert_eq!(rig.bits(rank), 8, "the flag badge flagged it; the reject went");
    rig.save();
    assert!(rig.tree.saved("b").unwrap().photos["p000002"].flag);
    assert!(rig.tree.saved("a").is_none(), "the same-named photo of folder a untouched");
    click(&rig.app, middle);
    assert_eq!(rig.asked.borrow().as_slice(), [rank], "a click elsewhere on the tile opens it");
    rig.ctrl("z", false);
    assert_eq!(rig.bits(rank), 16, "Ctrl+Z took the flag back (the reject before it returns)");
    assert_eq!(rig.current(), Some(rank), "one photo's Undo moves the outline to it (P4)");
}

/// A REFUSED FOLDER (its review file damaged): the key marks nothing there and P6's amber notice names the folder.
///
/// FALSIFIERS: `roll_marks.rs`, `act`: drop the `refused_words` push.
#[test]
fn a_mark_in_a_folder_whose_review_file_cannot_be_read_is_refused_and_said() {
    let rig = Rig::new(&["a", "b"], 3);
    fs::write(rig.tree.root.join("b").join(SELECTION_FILE), b"{").unwrap();
    let rank = rig.rank_of("b", 1);
    rig.outline(rank);
    rig.key("p");
    assert_eq!(rig.bits(rank), 0, "not marked");
    let notices = rig.notices.borrow();
    assert_eq!(notices.len(), 1);
    assert_eq!((notices[0].text.as_str(), notices[0].kind), ("Not marked — b's review data couldn't be read", 2));
    assert_eq!(fs::read(rig.tree.root.join("b").join(SELECTION_FILE)).unwrap(), b"{", "left untouched");
}

/// THE HOVERED TILE'S MARKS GO TO THE OVERLAY: while a tile is hovered the picture leaves its marks out of its ONE
/// instance (the overlay draws them as `GridThumb` does), and puts them back when the hover ends; a mark's receipt is
/// a partial redraw of that one tile (no re-layout).
///
/// FALSIFIERS: `roll_picture.rs`, `draw`: drop the `hidden` block (the marks stay on the hovered tile); `edit_marks`:
/// drop the `hidden` test (a receipt re-draws the GPU badge under the overlay).
#[test]
fn the_hovered_tiles_marks_are_drawn_by_the_overlay_and_return_after() {
    use crate::roll_picture::PICTURE_WORK;
    let Some(gpu) = require_gpu() else { return };
    let app = boot(1280., 800.);
    let tree = Tree::new(vec!["Event".into()], 8, None);
    let (readers, up) = (Readers::new(1), uploader(&gpu.0));
    let view = Rc::new(RefCell::new(view_with(&app, &tree, Some(gear(&readers, &up)), CellSize::MEDIUM)));
    crate::roll_view::wire_hover(&app, &view);
    library(&app, true);
    until(&app, &mut view.borrow_mut(), 8, true);
    draw(&app, &mut view.borrow_mut(), &gpu);
    // Every photo of this rig is online-only (`Readers::new(1)`): no thumbnail ever lands, and the worker answers each
    // head with "unavailable". While date answers are still on their way to the model, a build that takes some of
    // them is a new snapshot revision, which re-draws the WHOLE picture; a draw that only receives "no picture will
    // come" counts nothing, so a quiet draw does not say they are in. Wait for all eight on the shown snapshot BEFORE
    // the mark is sent: then the mark's own build is the last publication that changes the picture (a later one that
    // only carries counts keeps the picture's revision), and the hover below is counted against a picture nothing
    // replaces.
    draw_until(&app, &mut view.borrow_mut(), &gpu, "all eight date answers shown", |v| {
        v.shown_snapshot().is_some_and(|s| {
            s.order.photos.len() == 8
                && s.order.photos.iter().all(|k| s.folders[&k.folder].record.date(k.row as usize) == crate::library_record::DateSlot::Unavailable)
        })
    });
    let key = view.borrow_mut().snapshot().unwrap().order.photos[0];
    view.borrow().session.as_ref().unwrap().model.marks(key.folder, vec![(key.row, 8 | 2)]);
    draw_until(&app, &mut view.borrow_mut(), &gpu, "the picture shows the mark", |v| v.picture().unwrap().instances()[0].marks == 10);
    // The picture's own pending work (a fading outline or frame) is drawn out: a draw with nothing new to draw.
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        PICTURE_WORK.with(|n| n.set(0));
        draw(&app, &mut view.borrow_mut(), &gpu);
        if PICTURE_WORK.with(|n| n.get()) == 0 { break; }
        assert!(Instant::now() < end, "the picture never settled");
        std::thread::sleep(Duration::from_millis(5));
    }
    let snapshot = view.borrow().shown_snapshot().unwrap();
    let cell = snapshot.layout.tile_rect(0).unwrap();
    let pos = view.borrow().pos(&app);
    app.invoke_roll_hover_changed(true, (cell.x + 20.0) as f32, (cell.y - (pos - TOP_PAD) + 20.0) as f32);
    assert!(app.get_roll_hover_on(), "the tile is hovered");
    assert_eq!((app.get_roll_hover_flag(), app.get_roll_hover_rating()), (true, 2), "the overlay has its marks");
    PICTURE_WORK.with(|n| n.set(0));
    draw(&app, &mut view.borrow_mut(), &gpu);
    assert_eq!(view.borrow().picture().unwrap().instances()[0].marks, 0, "left out of the picture while hovered");
    assert_eq!(PICTURE_WORK.with(|n| n.get()), 1, "one tile re-drawn");
    view.borrow_mut().picture_mut().unwrap().edit_marks(&snapshot, key, 16);
    assert_eq!(view.borrow().picture().unwrap().instances()[0].marks, 0, "a receipt keeps it out while hovered");
    app.invoke_roll_hover_changed(false, 0.0, 0.0);
    draw(&app, &mut view.borrow_mut(), &gpu);
    assert_eq!(view.borrow().picture().unwrap().instances()[0].marks, 10, "back in the picture when the hover ends");
    library(&app, false);
    view.borrow_mut().frame(&app, None);
}

// ── PART B: THE PHOTO VIEW ON A LIST OF SEVERAL FOLDERS ──────────────────────────────────────────────────────────

/// The photo view's list of the roll's two folders (three photos each, the same names), installed as the Library's
/// several-folder list, with the manager bound to it as `main.rs` binds it (its mirror writes this store).
struct Photo {
    store: Rc<crate::review_store::ReviewStore>,
    list: Arc<Mutex<crate::identity::LiveList>>,
    rows: Vec<Rc<crate::folder_table::FolderRow>>,
    /// Its folder table (the sidecar switch's rows read each folder's record of what was synced: `xmp_catch_up_tests.rs`).
    table: Rc<crate::folder_table::FolderTable>,
    _saving: Rc<RefCell<crate::library_saving::LibrarySaving>>,
}
impl Photo {
    /// The photo view on a list of every folder of the roll, opened from the Library.
    fn over(rig: &Rig) -> Self {
        Self::of(rig, |_| true, true)
    }
    /// The photo view on the folders `keep` takes (`library`: the list was opened from the Library).
    fn of(rig: &Rig, keep: impl Fn(&Path) -> bool, library: bool) -> Self {
        let s = rig.shown();
        let table = Rc::new(crate::folder_table::FolderTable::new());
        let (mut shots, mut owners, mut rows) = (Vec::new(), Vec::new(), Vec::new());
        for node in s.folders.values().filter(|n| n.record.len() > 0 && keep(&n.path)) {
            let row = table.keep_beside(&node.path.to_string_lossy());
            rows.push(row.clone());
            for r in 0..node.record.len() {
                shots.push(node.record.shot(&node.path, r));
                owners.push(row.folder);
            }
        }
        Self::install(shots, owners, rows, table, library)
    }

    fn install(shots: Vec<Shot>, owners: Vec<crate::identity::FolderIx>, rows: Vec<Rc<crate::folder_table::FolderRow>>,
        table: Rc<crate::folder_table::FolderTable>, library: bool) -> Self {
        let shots = Arc::new(shots);
        let landing = table.land_list((&[], &crate::identity::ShotIndex::default()), &shots, &owners);
        table.prepare_window(&owners);
        let store = Rc::new(crate::review_store::ReviewStore::new(table.clone()));
        store.install(landing.index.clone(), vec![0; shots.len()], vec![0; shots.len()]);
        let list = Arc::new(Mutex::new(crate::identity::LiveList::new(shots.clone(), landing.index.clone())));
        let saving = crate::library_persistence::bind(Rc::new(Cell::new(0)), table.clone(), list.clone(), store.clone(), Rc::new(|| {}));
        crate::library_open::install_context(library, shots, landing.index);
        Self { store, list, rows, table, _saving: saving }
    }
    /// The place in the list of the photo `name` of the folder `shoot`.
    fn position(&self, shoot: &str, name: &str) -> usize {
        let list = self.list.lock().unwrap();
        list.iter().position(|s| s.name == name && s.jpg.as_ref().is_some_and(|p| p.parent().unwrap().ends_with(shoot)))
            .expect("in the list")
    }
}
impl Drop for Photo {
    fn drop(&mut self) {
        crate::library_open::install_context(false, Arc::new(Vec::new()), Arc::new(crate::identity::ShotIndex::default()));
    }
}

/// PART B: on a list of two folders, a star, a flag and a group go to each photo's OWN folder through the manager:
/// the photo view's store follows (the stage, the strip and the grid read it), the roll's badges follow from the
/// receipts, the same-named photo of the other folder is untouched; the group is ONE Undo that says its counted
/// sentence and moves nothing; one photo's Undo in the photo view shows that photo (`show_or_say`). The write gate
/// still holds turns: the photo view's turn handlers route around it to the Library's manager (`roll_turns.rs`).
///
/// FALSIFIERS: `roll_marks.rs`, `photo_view_mark`: drop `view.locate(folder)` for the first folder's index (resolve by
/// name: the wrong folder is flagged); `library_marks::record`: `group: false` always (the group's Undo shows one
/// photo); `write_gate.rs`: `marks_through_library` false (the handlers keep holding: the source row).
#[test]
fn the_photo_view_on_several_folders_marks_each_photo_in_its_own_folder() {
    let rig = Rig::new(&["a", "b"], 3);
    let photo = Photo::over(&rig);
    assert!(crate::library_open::marks_through_library(), "the list spans two folders");
    assert!(!crate::library_open::permit(crate::library_open::WriteAction::Rotation), "the write gate holds turns");
    library(&rig.app, false);
    let notices = RefCell::new(Vec::new());
    let p = |positions: &[usize], marks: &[crate::library_saving::LibraryMark], verb| {
        crate::roll_view::photo_view_mark(&rig.app, &photo.list, &photo.store, positions, marks, verb, positions.len() > 1, &notices).expect("marked")
    };
    p(&[1], &[crate::library_saving::LibraryMark::Flag(true)], "Flag");
    assert_eq!(photo.store.marks_at(1), crate::MARK_FLAG, "the photo view's store follows (the manager's mirror)");
    assert_eq!(rig.bits(rig.rank_of("a", 1)), 8, "the roll's badge follows from the receipt");
    rig.save();
    assert!(rig.tree.saved("a").unwrap().photos["p000001"].flag, "flagged in its own folder");
    assert!(rig.tree.saved("b").is_none(), "the same-named photo of the other folder untouched");
    let group = p(&[0, 4], &[crate::library_saving::LibraryMark::Rating(4)], "Rating");
    assert_eq!(group.changed.len(), 2);
    assert_eq!((photo.store.rating_at(0), photo.store.rating_at(4)), (4, 4));
    let shown = RefCell::new(Vec::new());
    crate::transfers::library_undo_shown(&rig.app, true, &rig.view, &photo.list, &notices, &Cell::new(false), &Cell::new(0), "",
        &|i, s: &str| shown.borrow_mut().push((i, s.to_owned())), &photo.store, 0);
    assert_eq!((photo.store.rating_at(0), photo.store.rating_at(4)), (0, 0), "one Undo took the group back in both folders");
    assert!(shown.borrow().is_empty(), "a group moves nothing");
    assert_eq!(rig.app.get_toast_text().as_str(), "Rating reverted on 2 photos", "its counted sentence");
    crate::transfers::library_undo_shown(&rig.app, true, &rig.view, &photo.list, &notices, &Cell::new(false), &Cell::new(0), "",
        &|i, s: &str| shown.borrow_mut().push((i, s.to_owned())), &photo.store, 0);
    assert_eq!(photo.store.marks_at(1), 0, "the flag taken back");
    assert_eq!(shown.borrow().as_slice(), [(1, "Rating restored".to_owned())], "one photo's Undo shows that photo");
    assert!(notices.borrow().is_empty());
}

/// R57 R8, A REFUSED STAR (Codex's review 57): on the photo view on two folders, a star on a photo whose folder's review
/// data cannot be read is refused (P6's notice) and the photo's stars keep showing what it holds, from the stage's
/// stars (`set-rating`) and from the photo's tile (`sel-set-rating`); in a folder that accepts, the stars follow.
/// The handlers are installed as `photo_marks.rs` installs them (`photo_view_rate`; the source row pins that).
///
/// FALSIFIER: `roll_marks.rs`, `photo_view_rate`: publish `n` (the requested stars) instead of the store's value.
#[test]
fn a_refused_star_on_several_folders_keeps_the_saved_stars_on_screen() {
    let rig = Rig::new(&["a", "b"], 3);
    let photo = Photo::over(&rig);
    fs::write(rig.tree.root.join("b").join(SELECTION_FILE), b"{").unwrap();
    library(&rig.app, false);
    let (refused, accepted) = (photo.position("b", "p000001"), photo.position("a", "p000002"));
    let cur = Rc::new(Cell::new(refused));
    let notices = Rc::new(RefCell::new(Vec::new()));
    let (aw, l, st, n, c) = (rig.app.as_weak(), photo.list.clone(), photo.store.clone(), notices.clone(), cur.clone());
    rig.app.on_set_rating(move |v| {
        if let Some(a) = aw.upgrade() { crate::roll_view::photo_view_rate(&a, &l, &st, c.get(), v, true, &n); }
    });
    let (aw, l, st, n, c) = (rig.app.as_weak(), photo.list.clone(), photo.store.clone(), notices.clone(), cur.clone());
    rig.app.on_sel_set_rating(move |idx, v, _| {
        let idx = idx as usize;
        if let Some(a) = aw.upgrade() { crate::roll_view::photo_view_rate(&a, &l, &st, idx, v, idx == c.get(), &n); }
    });
    rig.app.set_rating(0);
    rig.app.invoke_set_rating(3);
    assert_eq!(photo.store.rating_at(refused), 0, "refused");
    assert_eq!(rig.app.get_rating(), 0, "the stage's stars keep the saved value, not the requested 3");
    assert_eq!(notices.borrow().len(), 1, "P6's notice");
    rig.app.invoke_sel_set_rating(refused as i32, 4, false);
    assert_eq!(rig.app.get_rating(), 0, "the tile's star on the photo on stage: the same");
    cur.set(accepted);
    rig.app.invoke_set_rating(2);
    assert_eq!((photo.store.rating_at(accepted), rig.app.get_rating()), (2, 2), "a folder that accepts: the stars follow");
}

/// R57 R8, A GROUP UNDO ON THE PHOTO ON STAGE: on the photo view on two folders, a group flag that includes the photo on
/// stage, then Ctrl+Z through Slint's key dispatcher: the store and the stage's flag both lose it, and nothing moves
/// (the reference's grouped Undo); Ctrl+Y puts both back. Undo and Redo are installed as `main.rs` installs them.
///
/// FALSIFIER: `transfers.rs`, `library_undo_shown`: drop the `touched_current` refresh (the stage keeps the flag).
#[test]
fn a_group_undo_and_redo_that_touch_the_photo_on_stage_refresh_its_controls_and_move_nothing() {
    let rig = Rig::new(&["a", "b"], 3);
    let photo = Photo::over(&rig);
    library(&rig.app, false);
    let (cur, other) = (photo.position("a", "p000001"), photo.position("b", "p000002"));
    let moved = Rc::new(RefCell::new(Vec::new()));
    for back in [true, false] {
        let (aw, v, l, st, n, m) = (rig.app.as_weak(), rig.view.clone(), photo.list.clone(), photo.store.clone(), rig.notices.clone(), moved.clone());
        let step = move || {
            let Some(app) = aw.upgrade() else { return };
            crate::transfers::library_undo_shown(&app, back, &v, &l, &n, &Cell::new(false), &Cell::new(0), "",
                &|i, _| m.borrow_mut().push(i), &st, cur);
        };
        if back { rig.app.on_undo(step) } else { rig.app.on_redo(step) }
    }
    let notices = RefCell::new(Vec::new());
    crate::roll_view::photo_view_mark(&rig.app, &photo.list, &photo.store, &[cur, other], &[crate::library_saving::LibraryMark::Flag(true)],
        "Flag", true, &notices).expect("marked");
    crate::support::sync_cull_ui(&rig.app, photo.store.rating_at(cur), photo.store.marks_at(cur)); // as `bulk_apply`
    assert!(rig.app.get_flagged());
    rig.ctrl("z", false);
    assert_eq!(photo.store.marks_at(cur), 0, "Ctrl+Z took the group back");
    assert!(!rig.app.get_flagged(), "and the stage's flag with it");
    rig.ctrl("z", true);
    assert_eq!(photo.store.marks_at(cur), crate::MARK_FLAG, "Ctrl+Shift+Z re-applied it");
    assert!(rig.app.get_flagged(), "and the stage's flag with it");
    assert!(moved.borrow().is_empty(), "a group moves nothing");
}

/// R57 R8, THE RETURN TO PHOTO WITHOUT NAVIGATION: the roll opened over an ordinary folder's photo; P on that photo's
/// tile flags it (the store follows through the manager's mirror); the title bar's Photo switch returns to the photo
/// view, and the window's edge step (`returned_to_photo`, as the tick calls it) shows the flag on the stage, so the
/// next toggle reads the photo's real state.
///
/// FALSIFIER: `library_persistence.rs`, `returned_to_photo`: drop the `sync_cull_ui` (the stage keeps no flag).
#[test]
fn back_in_the_photo_view_without_navigation_the_stage_shows_a_mark_made_in_the_roll() {
    let rig = Rig::new(&["a", "b"], 3);
    let photo = Photo::of(&rig, |p| p.ends_with("a"), false);
    let cur = photo.position("a", "p000001");
    rig.outline(rig.rank_of("a", 1));
    rig.key("p");
    assert_eq!(photo.store.marks_at(cur), crate::MARK_FLAG, "the manager's mirror put the flag in the photo view's store");
    assert!(!rig.app.get_flagged());
    rig.app.invoke_toolbar_action("photo-view".into(), 0.0, 0.0);
    flush();
    assert!(!rig.app.get_library_mounted(), "the title bar's switch went back to the photo view");
    let shots = photo.list.lock().unwrap().iter().cloned().collect::<Vec<_>>();
    crate::library_persistence::returned_to_photo(&rig.app, &photo.rows[0], &shots, &photo.store, cur);
    assert!(rig.app.get_flagged(), "the stage shows the flag made in the roll");
}

/// R57 R9 (Codex's review 57): AN ORDINARY MARK'S UNDO AFTER A LIST OF SEVERAL FOLDERS OPENED. A photo flagged in the
/// photo view on its own folder (its file holds the flag; its Undo entry survived the landing) is in the list of two
/// folders now on screen; Ctrl+Z through Slint's key dispatcher takes the flag back in ITS folder's review file through
/// the Library's manager (the same-named photo of the other folder untouched), and Ctrl+Shift+Z re-applies it, each under
/// the entry's own stamp; a turn on top of the stack stays held (not stepped, left on the stack). Undo and Redo are
/// installed as `transfers.rs` installs them for such an entry (`step_marks_through` with `photo_view_write`).
///
/// FALSIFIER: `review_store.rs`, `step_marks_through`: return `None` first (the held refusal of BASE: the flag stays).
#[test]
fn an_ordinary_mark_s_undo_and_redo_step_on_a_list_of_several_folders() {
    use crate::review_store::{ReviewCommands, Review};
    let rig = Rig::new(&["a", "b"], 3);
    let photo = Photo::over(&rig);
    library(&rig.app, false);
    let pos = photo.position("b", "p000001");
    let (stamps, history) = (rig._keep.0.clone(), rig._keep.1.clone());
    let cmd = Rc::new(ReviewCommands::new(photo.store.clone(), history.clone(), stamps.clone(), Rc::new(Cell::new(0))));
    let notices = Rc::new(RefCell::new(Vec::new()));
    // The ordinary flag, made before the list opened: the file holds it, the entry holds the values before it.
    crate::roll_view::photo_view_write(&rig.app, &photo.list, &photo.store, &[(pos, Review { rating: 0, mark: crate::MARK_FLAG })], &notices);
    let seq = crate::next_act_seq(&stamps);
    crate::support::push_undo(&history, seq, photo.store.id_at(pos).unwrap(), 0, 0);
    for back in [true, false] {
        let (aw, c, l, st, n) = (rig.app.as_weak(), cmd.clone(), photo.list.clone(), photo.store.clone(), notices.clone());
        let step = move || {
            let Some(a) = aw.upgrade() else { return };
            c.step_marks_through(back, 0, &|targets| crate::roll_view::photo_view_write(&a, &l, &st, targets, &n));
        };
        if back { rig.app.on_undo(step) } else { rig.app.on_redo(step) }
    }
    rig.save();
    assert!(rig.tree.saved("b").unwrap().photos["p000001"].flag, "the flag is in b's review file");
    rig.ctrl("z", false);
    assert_eq!(photo.store.marks_at(pos), 0, "Ctrl+Z took the flag back");
    rig.save();
    assert!(rig.tree.saved("b").is_none_or(|b| !b.photos.get("p000001").is_some_and(|s| s.flag)), "in b's review file");
    assert!(rig.tree.saved("a").is_none_or(|a| !a.photos.get("p000001").is_some_and(|s| s.flag)), "a's same-named photo untouched");
    assert_eq!(history.borrow().redo.last().map(|act| act.seq), Some(seq), "the mirror keeps the entry's stamp");
    rig.ctrl("z", true);
    assert_eq!(photo.store.marks_at(pos), crate::MARK_FLAG, "Ctrl+Shift+Z re-applied it");
    rig.save();
    assert!(rig.tree.saved("b").unwrap().photos["p000001"].flag);
    assert_eq!(history.borrow().undo.last().map(|act| act.seq), Some(seq));
    assert!(notices.borrow().is_empty());
    // A turn stays held: not stepped, left where it is.
    history.borrow_mut().undo.push(crate::support::Act { seq: crate::next_act_seq(&stamps),
        entry: crate::support::UndoEntry::Rot { name: "p000001".into(), id: photo.store.id_at(pos).unwrap(), delta: 0 } });
    assert!(cmd.step_marks_through(true, 0, &|_| panic!("a turn is never written")).is_none());
    assert!(matches!(history.borrow().undo.last().map(|act| &act.entry), Some(crate::support::UndoEntry::Rot { .. })));
}

/// R57 R2 (Codex's review 57): A BADGE PRESS IS BOUND TO ITS PHOTO. A press on one tile's flag badge, held while the
/// pointer moves onto another tile's flag badge, and released there marks NOTHING, as the grid's badge does (its
/// `TouchArea` says `clicked` only for a press and a release on the same badge); the reject badge likewise; a press and
/// a release on the same badge still marks that photo. Real pointer events through Slint's dispatcher.
///
/// FALSIFIER: `roll_marks.rs`, `wire`: on the release, mark the hovered tile without comparing it with the pressed one
/// (BASE: the photo under the release is flagged).
#[test]
fn a_badge_press_released_on_another_tile_s_badge_marks_nothing() {
    let rig = Rig::new(&["a", "b"], 6);
    let (one, two) = (rig.rank_of("a", 1), rig.rank_of("b", 2));
    let flag = |rank: usize| { let w = rig.width(rank); rig.at(rank, w - 4.0 - 18.0 - 4.0 - 9.0, 4.0 + 9.0) };
    let reject = |rank: usize| { let w = rig.width(rank); rig.at(rank, w - 4.0 - 9.0, 4.0 + 9.0) };
    for (at, what) in [(&flag as &dyn Fn(usize) -> (f32, f32), "flag"), (&reject, "reject")] {
        let (from, to) = (at(one), at(two));
        mouse(&rig.app, from.0, from.1, None);
        mouse(&rig.app, from.0, from.1, Some(true));
        mouse(&rig.app, to.0, to.1, None);
        assert!(rig.app.get_roll_hover_on(), "the pointer is over the second tile");
        mouse(&rig.app, to.0, to.1, Some(false));
        assert_eq!(rig.bits(two), 0, "{what}: the photo under the release is not marked");
        assert_eq!(rig.bits(one), 0, "{what}: nor the pressed one");
    }
    assert!(rig.asked.borrow().is_empty(), "nothing opened");
    click(&rig.app, flag(two));
    assert_eq!(rig.bits(two), 8, "a press and a release on the same badge flags that photo");
    assert_eq!(rig.bits(one), 0);
}

/// R57 R13, ITS FIRST HALF (Codex's review 57): A BULK ACTION IS A GROUP WHATEVER ITS SIZE. On the photo view on two
/// folders with one photo on stage, the bulk handler marks ONE other chosen photo (as `bulk_apply` hands it, `group`
/// true); Ctrl+Z through Slint's dispatcher says the counted sentence and moves nothing (the reference's grouped Undo),
/// never a jump to that photo. Undo is installed as `main.rs` installs it; that `bulk_apply` marks as a group is the
/// rule `the_bulk_handler_marks_as_a_group_whatever_its_size`.
///
/// FALSIFIER: `roll_marks.rs`, `photo_view_mark`: record the kind as `positions.len() > 1` (BASE: a one-photo group's
/// Undo jumps to the photo).
#[test]
fn a_bulk_action_on_one_photo_is_undone_as_a_group_and_moves_nothing() {
    let rig = Rig::new(&["a", "b"], 3);
    let photo = Photo::over(&rig);
    library(&rig.app, false);
    let (cur, chosen) = (photo.position("a", "p000001"), photo.position("b", "p000002"));
    let moved = Rc::new(RefCell::new(Vec::new()));
    let (aw, v, l, st, n, m) = (rig.app.as_weak(), rig.view.clone(), photo.list.clone(), photo.store.clone(), rig.notices.clone(), moved.clone());
    rig.app.on_undo(move || {
        let Some(app) = aw.upgrade() else { return };
        crate::transfers::library_undo_shown(&app, true, &v, &l, &n, &Cell::new(false), &Cell::new(0), "", &|i, _| m.borrow_mut().push(i), &st, cur);
    });
    let notices = RefCell::new(Vec::new());
    crate::roll_view::photo_view_mark(&rig.app, &photo.list, &photo.store, &[chosen], &[crate::library_saving::LibraryMark::Flag(true)],
        "Flag", true, &notices).expect("marked");
    assert_eq!(photo.store.marks_at(chosen), crate::MARK_FLAG);
    rig.ctrl("z", false);
    assert_eq!(photo.store.marks_at(chosen), 0, "Ctrl+Z took it back");
    assert!(moved.borrow().is_empty(), "a group of one moves nothing: {:?}", moved.borrow());
    assert!(rig.app.get_toast_text().as_str().starts_with("Flag reverted"), "its counted sentence: {}", rig.app.get_toast_text());
}

/// R57 R12 (Codex's review 57): A MONTH'S COVER THAT IS REJECTED ON THE DAY TILES IS REPLACED. One folder of four photos
/// on four days of one month, Timeline; Months shows its cover; back on the photo tiles, X (a real key) rejects that
/// cover photo; on Months again the cover is another photo of the month (the selector takes a rejected photo only when
/// every photo of the group is rejected), with no further date or review read.
///
/// FALSIFIER: `roll_marks.rs`, `RollView::marked`: drop the `model.marks` hand-over (BASE: the order worker never
/// learns of the reject and the prepared cover stays the rejected photo).
#[test]
fn rejecting_a_month_s_cover_on_the_photo_tiles_replaces_that_cover() {
    use crate::roll_model::{Cut, TimelineLevel};
    let rig = Rig::new(&["a"], 4);
    RollView::wire_timeline(&rig.app, &rig.view); // as `library_bridge.rs` wires it (this rig does not)
    let snap = rig.shown();
    let dates = snap.order.photos.iter().enumerate()
        .map(|(i, &p)| (p, DateSlot::Known(1_700_000_000 + i as i64 * 86_400), 0)).collect();
    rig.view.borrow().session.as_ref().unwrap().model.dates(dates);
    let settle = |what: &str, ready: &dyn Fn(&RollSnapshot) -> bool| {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            rig.frame();
            if rig.view.borrow().shown_snapshot().is_some_and(|s| ready(&s)) { return; }
            assert!(Instant::now() < end, "never: {what}");
            std::thread::yield_now();
        }
    };
    settle("the dates", &|s| s.folders.values().all(|n| (0..n.record.len()).all(|i| n.record.date(i) != DateSlot::Unread)));
    rig.app.invoke_roll_pick_timeline(true);
    settle("the Timeline", &|s| s.cut == Cut::Timeline(TimelineLevel::AllPhotos));
    rig.app.invoke_roll_pick_level(2);
    settle("Months", &|s| s.cut == Cut::Timeline(TimelineLevel::Months));
    let cover = rig.shown().card_groups().unwrap().groups[0].covers[0];
    rig.app.invoke_roll_pick_level(0);
    settle("the photo tiles", &|s| s.cut == Cut::Timeline(TimelineLevel::AllPhotos));
    let rank = rig.shown().order.ranks[&cover];
    rig.outline(rank);
    rig.key("x");
    assert_eq!(rig.bits(rank) & 16, 16, "X rejected the cover photo");
    rig.app.invoke_roll_pick_level(2);
    settle("Months again", &|s| s.cut == Cut::Timeline(TimelineLevel::Months));
    let end = Instant::now() + Duration::from_secs(3);
    while rig.shown().card_groups().unwrap().groups[0].covers[0] == cover && Instant::now() < end {
        rig.frame();
        std::thread::yield_now();
    }
    assert_ne!(rig.shown().card_groups().unwrap().groups[0].covers[0], cover, "the rejected photo is no longer the month's cover");
}

// ── R61 A5: THE ORDINARY PHOTO VIEW TELLS THE ORDER WORKER ───────────────────────────────────────────────────────

/// The R61 A5 rows' pieces: one folder of four photos on four days of one month; the ordinary photo view on that folder
/// (its own list, not the Library's) wired to the roll as `library_bridge.rs` wires it (`RollView::wire_review`), its mark
/// commands (`ReviewCommands`), and the photo view's arms of `main.rs`'s handlers, which this rig cannot install: the
/// printable-key handler's (`set-reject` / `set-flag` with the stage's opposite, or the Library's `mark_key`),
/// `on_set_reject` and `on_set_flag` (the command on the photo on stage, then the stage's two marks), Ctrl+Z and
/// Ctrl+Shift+Z (the command's Undo and Redo).
struct Ordinary {
    rig: Rig,
    photo: Photo,
    cmd: Rc<crate::review_store::ReviewCommands>,
    /// The photo on stage: its place in the photo view's list.
    cur: Rc<Cell<usize>>,
}
impl Ordinary {
    fn new() -> Self {
        use crate::review_store::ReviewCommands;
        let rig = Rig::new(&["a"], 4);
        RollView::wire_timeline(&rig.app, &rig.view); // as `library_bridge.rs` wires it (this rig does not)
        let photo = Photo::of(&rig, |p| p.ends_with("a"), false);
        RollView::wire_review(&rig.view, &photo.store, photo.list.clone());
        let cmd = Rc::new(ReviewCommands::new(photo.store.clone(), rig._keep.1.clone(), rig._keep.0.clone(), Rc::new(Cell::new(0))));
        let cur = Rc::new(Cell::new(0));
        let (aw, v, n) = (rig.app.as_weak(), rig.view.clone(), rig.notices.clone());
        rig.app.on_key_typed(move |text, repeat| {
            let Some(app) = aw.upgrade() else { return };
            let Some(&(action, _, _)) = crate::ACTIONS.iter().find(|(_, _, d)| *d == text.as_str()) else { return };
            if crate::support::key_repeat_ignored(action, repeat) { return; }
            if app.get_library_mounted() {
                if let Some(ask) = MarkAsk::of_action(action) { crate::roll_view::mark_key(&app, &v, ask, &n); }
                return;
            }
            match action {
                "reject" => app.invoke_set_reject(!app.get_rejected()),
                "flag" => app.invoke_set_flag(!app.get_flagged()),
                _ => {}
            }
        });
        for bit in [crate::MARK_REJECT, crate::MARK_FLAG] {
            let (aw, c, at) = (rig.app.as_weak(), cmd.clone(), cur.clone());
            let set = move |on: bool| {
                let edited = c.store.id_at(at.get()).and_then(|id| c.set_mark(id, &|old| if on { bit } else { old & !bit }));
                let now = edited.map_or(0, |e| e.after.mark);
                if let Some(a) = aw.upgrade() {
                    a.set_flagged(now & crate::MARK_FLAG != 0);
                    a.set_rejected(now & crate::MARK_REJECT != 0);
                }
            };
            if bit == crate::MARK_REJECT { rig.app.on_set_reject(set) } else { rig.app.on_set_flag(set) }
        }
        let rot = Rc::new(crate::RotState::new(true));
        for back in [true, false] {
            let (c, at, rot) = (cmd.clone(), cur.clone(), rot.clone());
            let step = move || { let _ = if back { c.undo(&rot, &|_| {}, at.get()) } else { c.redo(&rot, &|_| {}, at.get()) }; };
            if back { rig.app.on_undo(step) } else { rig.app.on_redo(step) }
        }
        let snap = rig.shown();
        let dates = snap.order.photos.iter().enumerate()
            .map(|(i, &p)| (p, DateSlot::Known(1_700_000_000 + i as i64 * 86_400), 0)).collect();
        rig.view.borrow().session.as_ref().unwrap().model.dates(dates);
        let all = Self { rig, photo, cmd, cur };
        all.settle("the dates", &|s| s.folders.values().all(|n| (0..n.record.len()).all(|i| n.record.date(i) != DateSlot::Unread)));
        all
    }
    fn settle(&self, what: &str, ready: &dyn Fn(&RollSnapshot) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            self.rig.frame();
            if self.rig.view.borrow().shown_snapshot().is_some_and(|s| ready(&s)) { return; }
            assert!(Instant::now() < end, "never: {what}");
            std::thread::yield_now();
        }
    }
    /// The title bar's switch to the photo view with `row` of the folder on stage, the tick running while it is shown.
    fn to_photo(&self, row: u32) {
        self.rig.app.invoke_toolbar_action("photo-view".into(), 0.0, 0.0);
        flush();
        assert!(!self.rig.app.get_library_mounted(), "the photo view is shown");
        let at = self.photo.position("a", &format!("p{row:06}"));
        self.cur.set(at);
        crate::support::sync_cull_ui(&self.rig.app, self.photo.store.rating_at(at), self.photo.store.marks_at(at));
        self.rig.frames(3);
    }
    /// The title bar's switch straight back to the Library, which shows Months: the month's cover once the roll has
    /// settled on `want` (three seconds at most), by its row in the folder.
    fn months_cover(&self, want: u32) -> u32 {
        use crate::roll_model::{Cut, TimelineLevel};
        self.rig.frames(3);
        self.rig.app.invoke_toolbar_action("library".into(), 0.0, 0.0);
        flush();
        assert!(self.rig.app.get_library_mounted(), "the Library is shown");
        self.settle("Months", &|s| s.cut == Cut::Timeline(TimelineLevel::Months));
        let cover = || self.rig.shown().card_groups().unwrap().groups[0].covers[0].row;
        let end = Instant::now() + Duration::from_secs(3);
        while cover() != want && Instant::now() < end {
            self.rig.frame();
            std::thread::yield_now();
        }
        cover()
    }
    fn months(&self) {
        use crate::roll_model::{Cut, TimelineLevel};
        self.rig.app.invoke_roll_pick_timeline(true);
        self.settle("the Timeline", &|s| s.cut == Cut::Timeline(TimelineLevel::AllPhotos));
        self.rig.app.invoke_roll_pick_level(2);
        self.settle("Months", &|s| s.cut == Cut::Timeline(TimelineLevel::Months));
    }
}

/// R61 A5 (Codex's review 61): A MONTH'S COVER MARKED IN THE ORDINARY PHOTO VIEW IS REPLACED. Months shows the month's
/// settled cover (its first photo). The review's steps, each mark made in the ordinary one-folder photo view with the
/// window's tick running, each followed by the title bar's switch STRAIGHT back to Months:
///
/// 1. the real X key on the cover: the cover is the next photo;
/// 2. X again (the un-reject): the first photo is the cover again;
/// 3. Ctrl+Z (the Undo of the un-reject): rejected again, the cover is the second photo;
/// 4. Ctrl+Shift+Z (the Redo): the first photo again;
/// 5. a group reject of the first three photos (the bulk command, as `bulk_apply` hands it): the fourth is the cover,
///    and the order worker was told once for the folder, not once a photo;
/// 6. Ctrl+Z (the group's Undo), then the real P key on the third photo: a flagged photo outranks an unmarked one, so
///    a flag made in the photo view moves the cover too (the cover follows stars and flags as well as rejects).
///
/// The roll's badge follows each mark at once (it did before); the cover follows now.
///
/// FALSIFIER: `roll_view.rs`, `wire_review`: do not note the change for the order worker (BASE: the prepared cover stays
/// the rejected photo until something else invalidates it).
#[test]
fn a_cover_marked_in_the_ordinary_photo_view_is_replaced_on_months() {
    let o = Ordinary::new();
    o.months();
    let first = o.rig.shown().card_groups().unwrap().groups[0].covers[0].row;
    let rows: Vec<u32> = {
        let s = o.rig.shown();
        s.order.photos.iter().map(|k| k.row).collect()
    };
    assert_eq!(first, rows[0], "the month's cover is its first photo");
    let bits = |row: u32| o.rig.bits(o.rig.rank_of("a", row));
    // 1. the X key rejects the cover
    o.to_photo(rows[0]);
    o.rig.key("x");
    assert!(o.rig.app.get_rejected() && bits(rows[0]) & 16 != 0, "X rejected the photo on stage; the roll's badge follows");
    assert_eq!(o.months_cover(rows[1]), rows[1], "1: the rejected photo is no longer the month's cover");
    // 2. X again un-rejects it
    o.to_photo(rows[0]);
    o.rig.key("x");
    assert!(!o.rig.app.get_rejected() && bits(rows[0]) & 16 == 0, "X again took the reject back");
    assert_eq!(o.months_cover(rows[0]), rows[0], "2: the photo is the cover again");
    // 3. Undo, 4. Redo
    o.to_photo(rows[0]);
    o.rig.ctrl("z", false);
    assert!(bits(rows[0]) & 16 != 0, "Ctrl+Z put the reject back");
    assert_eq!(o.months_cover(rows[1]), rows[1], "3: Undo's reject replaces the cover");
    o.to_photo(rows[0]);
    o.rig.ctrl("z", true);
    assert!(bits(rows[0]) & 16 == 0, "Ctrl+Shift+Z took it off again");
    assert_eq!(o.months_cover(rows[0]), rows[0], "4: Redo's un-reject gives the cover back");
    // 5. a group: the first three rejected in one command
    o.to_photo(rows[3]);
    let ids: Vec<_> = rows[..3].iter().map(|&r| o.photo.store.id_at(o.photo.position("a", &format!("p{r:06}"))).unwrap()).collect();
    let told = crate::roll_view::REVIEW_NOTES.with(Cell::get);
    let edits = o.cmd.bulk(&ids, &|was| crate::review_store::Review { mark: crate::MARK_REJECT, ..was }, "Reject");
    assert_eq!(edits.len(), 3);
    assert_eq!(o.months_cover(rows[3]), rows[3], "5: a group reject leaves the one photo not rejected as the cover");
    assert_eq!(crate::roll_view::REVIEW_NOTES.with(Cell::get), told + 1, "the worker was told once for the folder");
    // 6. Undo of the group, then a flag on the third photo: it outranks the unmarked first
    o.to_photo(rows[2]);
    o.rig.ctrl("z", false);
    o.rig.key("p");
    assert!(o.rig.app.get_flagged() && bits(rows[2]) == 8, "the group is undone and P flagged the photo on stage");
    assert_eq!(o.months_cover(rows[2]), rows[2], "6: a flag made in the photo view moves the cover too");
}

/// R61 A5, WHILE NO TIMELINE WAS ASKED FOR: the roll has prepared no cover, so a mark in the ordinary photo view sends
/// the order worker nothing (it would build a whole snapshot for each one while a person culls): the roll's badge
/// follows, and no new snapshot is published. After a Timeline was shown once and the roll is back on Folder, a mark
/// in the photo view is noted (the cover prepared then is still held), and Months shows the replaced cover.
///
/// FALSIFIERS: `roll_view.rs`, the flush of the photo view's changes: drop the `timeline_asked` condition (a snapshot is
/// published for the first mark), or set it only while a Timeline is the requested cut (the last cover stays).
#[test]
fn a_photo_view_mark_tells_the_worker_only_once_a_timeline_was_asked_for() {
    let o = Ordinary::new();
    let rows: Vec<u32> = {
        let s = o.rig.shown();
        s.order.photos.iter().map(|k| k.row).collect()
    };
    o.rig.frames(5);
    let revision = o.rig.view.borrow_mut().snapshot().unwrap().revision;
    o.to_photo(rows[1]);
    o.rig.key("p");
    assert_eq!(o.rig.bits(o.rig.rank_of("a", rows[1])), 8, "the roll's badge follows the photo view's flag");
    for _ in 0..20 {
        o.rig.frame();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(o.rig.view.borrow_mut().snapshot().unwrap().revision, revision, "no snapshot was built for it");
    o.rig.key("p"); // the flag off again
    o.rig.app.invoke_toolbar_action("library".into(), 0.0, 0.0);
    flush();
    o.months();
    assert_eq!(o.rig.shown().card_groups().unwrap().groups[0].covers[0].row, rows[0]);
    // Back on Folder (the Timeline's covers stay prepared), then the reject in the photo view, then Months.
    o.rig.app.invoke_roll_pick_timeline(false);
    o.settle("Folder", &|s| s.cut == crate::roll_model::Cut::Folder);
    o.to_photo(rows[0]);
    o.rig.key("x");
    o.rig.frames(3);
    o.rig.app.invoke_toolbar_action("library".into(), 0.0, 0.0);
    flush();
    o.rig.app.invoke_roll_pick_timeline(true);
    o.rig.app.invoke_roll_pick_level(2);
    o.settle("Months", &|s| s.cut == crate::roll_model::Cut::Timeline(crate::roll_model::TimelineLevel::Months));
    let end = Instant::now() + Duration::from_secs(3);
    while o.rig.shown().card_groups().unwrap().groups[0].covers[0].row != rows[1] && Instant::now() < end {
        o.rig.frame();
        std::thread::yield_now();
    }
    assert_eq!(o.rig.shown().card_groups().unwrap().groups[0].covers[0].row, rows[1], "the cover prepared earlier is replaced");
}

// Falsifier: send only a worker CountEdits command from RollView::marked. No frame or
// worker acknowledgement runs between the user's key and reading the displayed publication.
#[test]
fn review_list62_library_mark_and_last_unmark_are_immediate() {
    let owner = 0.to_string();
    let rig = Rig::new(&[&owner], 4);
    rig.outline(0);
    rig.key("p");
    let picked = rig.shown();
    assert_eq!(picked.review_counts.picks, 1);
    assert_eq!(picked.review_window(crate::roll_model::ReviewFilter::Picks, None, 0..1)[0].rank, 0);
    rig.key("u");
    assert!(rig.shown().review_window(crate::roll_model::ReviewFilter::All, None, 0..1).is_empty());
    assert_eq!(rig.shown().review_counts.picks, 0);
    assert_eq!(picked.review_counts.picks, 1);
}

/// A MARK MADE IN THE PHOTO VIEW IS IN THE LIBRARY'S REVIEW PANEL (stage 5, the interface part 2, part C). The panel is
/// open on Picks over the Library and empty. In the ordinary photo view (the panel still open: there it shows the photo
/// view's own list) the real P key flags the photo on stage; back in the Library the panel's Picks holds that photo and
/// counts 1 at its first frames. X on it in the photo view (the reject replaces the flag): back in the Library Picks is
/// empty again and Rejects holds it.
///
/// FALSIFIER (run red first): `roll_review.rs`, `review_frame`: the list's key without the review list's publication
/// (`published`): the panel keeps the list it made before the mark.
#[test]
fn a_mark_made_in_the_photo_view_is_in_the_library_s_review_panel() {
    use slint::Model;
    let o = Ordinary::new();
    let app = &o.rig.app;
    crate::roll_view::wire_review_panel(app, &o.rig.view, o.rig.notices.clone());
    let aw = app.as_weak();
    app.on_set_filter(move |i| { if let Some(a) = aw.upgrade() { a.set_filter_mode(i); } });
    // The window's timer: its own check, then the roll's frame.
    let tick = |n: usize| for _ in 0..n { crate::clipboard::close_stale_context_menus(app); o.rig.frame(); };
    let panel = || -> Vec<(String, bool, bool)> {
        let m = app.get_rv_rows();
        (0..m.row_count()).filter_map(|r| m.row_data(r)).flat_map(|row| {
            let b = row.has_b.then(|| (row.b.name.to_string(), row.b.flag, row.b.reject));
            std::iter::once((row.a.name.to_string(), row.a.flag, row.a.reject)).chain(b)
        }).collect()
    };
    let rows: Vec<u32> = o.rig.shown().order.photos.iter().map(|k| k.row).collect();
    let name = format!("p{:06}", rows[1]);
    app.set_sel_open(true);
    app.invoke_set_filter(1);
    flush();
    tick(3);
    assert!(app.get_rv_lib() && panel().is_empty() && app.get_rv_count_picks() == 0, "over the Library: Picks is empty");
    // P in the photo view, the panel left open.
    o.to_photo(rows[1]);
    o.rig.key("p");
    tick(2);
    assert!(app.get_flagged() && app.get_sel_open() && !app.get_rv_lib(), "P flagged the photo on stage; the panel shows the photo view's list");
    app.invoke_toolbar_action("library".into(), 0.0, 0.0);
    flush();
    tick(2);
    assert_eq!((panel(), app.get_rv_count_picks(), app.get_rv_row_count()), (vec![(name.clone(), true, false)], 1, 1), "back in the Library: the photo is on Picks");
    tick(4);
    assert_eq!(panel().len(), 1, "and stays while the timer runs");
    // X in the photo view: the reject replaces the flag.
    o.to_photo(rows[1]);
    o.rig.key("x");
    tick(2);
    assert!(app.get_rejected());
    app.invoke_toolbar_action("library".into(), 0.0, 0.0);
    flush();
    tick(2);
    assert_eq!((panel(), app.get_rv_count_picks(), app.get_rv_count_rejects()), (Vec::new(), 0, 1), "back in the Library: it left Picks");
    app.invoke_set_filter(2);
    tick(1);
    assert_eq!(panel(), vec![(name, false, true)], "and is on Rejects");
}

/// Show all from the photo view builds the list without drawing the Library. Once it lands, neither
/// the temporary opening list nor a drawn snapshot is available to bind a mark or its Undo.
#[test]
fn direct_combined_photo_marks_without_showing_the_library() {
    use crate::library_saving::LibraryMark;
    let tree = Real::new(&["a", "b"], 1);
    let rig = Rig::wired(tree.clone(), move |root, w, s| RollModel::start(tree.clone(), root, app_walk_config(), w, s));
    rig.view.borrow_mut().unshown(true);
    rig.until(2);
    let list = rig.view.borrow().list().expect("the unshown walk");
    let open = Rc::new(RefCell::new(crate::library_open::OpenSession::for_counter_test()));
    crate::library_open::bind(&open);
    open.borrow_mut().open_at_rank(list.clone(), 0).unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    let ready = loop {
        if let Some(ready) = open.borrow_mut().poll(None) { break ready; }
        assert!(Instant::now() < until);
        std::thread::yield_now();
    };
    let table = Rc::new(crate::folder_table::FolderTable::new());
    let rows = list.folders.values().map(|n| table.keep_beside(&n.path.to_string_lossy())).collect();
    let photo = Photo::install(ready.prepared.shots.clone(), ready.prepared.owners.clone(), rows, table, true);
    assert!(open.borrow_mut().accepted(&ready, &photo.store.index()));
    rig.view.borrow_mut().unshown(false);
    rig.frame();
    assert!(!rig.app.get_library_mounted() && rig.view.borrow().list().is_none());
    assert!(crate::library_open::marks_through_library());

    let a = photo.position("a", "p000000");
    let b = photo.position("b", "p000000");
    let marks = || (photo.store.marks_at(a), photo.store.marks_at(b));
    for (pos, mark, verb) in [(a, LibraryMark::Flag(true), "Flag"), (b, LibraryMark::Reject(true), "Reject")] {
        let marked = crate::roll_view::photo_view_mark(&rig.app, &photo.list, &photo.store, &[pos], &[mark], verb, false,
            &rig.notices).expect("a mark on the installed list");
        assert_eq!(marked.changed.len(), 1);
    }
    assert_eq!(marks(), (crate::MARK_FLAG, crate::MARK_REJECT));
    for (back, value) in [(true, 0), (false, crate::MARK_REJECT)] {
        let step = crate::roll_view::mark_step(&rig.app, &rig.view, back, &rig.notices, None).unwrap();
        assert_eq!((step.applied, step.total), (1, 1));
        assert_eq!(marks(), (crate::MARK_FLAG, value));
    }
    rig.save();
    assert!(rig.tree.saved("a").unwrap().photos["p000000"].flag);
    assert!(rig.tree.saved("b").unwrap().photos["p000000"].reject);
}

/// A member scan lands in the open list while the parked Library still displays its old rows.
#[test]
fn a_new_member_photo_and_a_parked_tile_are_marked_in_one_action() {
    let folders: Vec<_> = (0..2).map(|i| i.to_string()).collect();
    let rig = Rig::new(&[&folders[0], &folders[1]], 2);
    let shown = rig.shown();
    let initial = Photo::over(&rig);
    let open = Rc::new(RefCell::new(crate::library_open::OpenSession::for_counter_test()));
    crate::library_open::bind(&open);
    open.borrow_mut().open_at_rank(shown.clone(), 0).unwrap();
    let wait = || {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if let Some(ready) = open.borrow_mut().poll(None) { break ready; }
            assert!(std::time::Instant::now() < until);
            std::thread::yield_now();
        }
    };
    let first = wait();
    assert!(open.borrow_mut().accepted(&first, &initial.store.index()));
    let node = &shown.folders[&first.prepared.keys[0].folder];
    let mut member = node.record.shots(&node.path);
    let mut incoming = member[0].clone();
    incoming.name = usize::MAX.to_string();
    incoming.jpg = Some(node.path.join(&incoming.name).with_extension("jpg"));
    let name = incoming.name.clone();
    member.push(incoming);
    let scan = crate::support::take_out_scan(&member, &[], (*node.path).clone(), None,
        Default::default(), false, None, crate::support::AppliedScan {
            sort: (crate::support::SortMethod::Name, false), review_load: crate::support::ReviewLoad::Absent,
        });
    assert!(crate::library_open::reconcile_scan(scan, None, &[], None).is_err());
    let ready = wait();
    let pos = ready.prepared.shots.iter().position(|s| s.name == name).unwrap();
    let peer = ready.prepared.owners.iter().position(|&owner| owner != node.record.folder).unwrap();
    let table = Rc::new(crate::folder_table::FolderTable::new());
    let rows = shown.folders.values().map(|n| table.keep_beside(&n.path.to_string_lossy())).collect();
    let photo = Photo::install(ready.prepared.shots.clone(), ready.prepared.owners.clone(), rows, table, true);
    assert!(open.borrow_mut().accepted(&ready, &photo.store.index()));
    let notices = RefCell::new(Vec::new());
    let marked = crate::roll_view::photo_view_mark(&rig.app, &photo.list, &photo.store, &[pos, peer],
        &[crate::library_saving::LibraryMark::Flag(true)], "Flag", true, &notices).unwrap();
    assert_eq!(marked.changed.len(), 2);
    assert_eq!(photo.store.marks_at(pos), crate::MARK_FLAG);
    assert_eq!(photo.store.marks_at(peer), crate::MARK_FLAG);
    assert!(shown.folders[&node.ix].record.named_row(&name).is_none());
    rig.save();
    let bytes = fs::read(crate::support::review_write_target(&node.path)).unwrap();
    assert!(crate::support::parse_selection(&bytes).unwrap().photos[&name].flag);
    for (back, value) in [(true, 0), (false, crate::MARK_FLAG)] {
        let step = crate::roll_view::mark_step(&rig.app, &rig.view, back, &notices, None).unwrap();
        assert!(step.group);
        assert_eq!((step.applied, step.total), (2, 2));
        assert_eq!((photo.store.marks_at(pos), photo.store.marks_at(peer)), (value, value));
    }

}

#[path = "roll_turns_tests.rs"]
mod turns_rows; // the brief LTURN: turning photos in the Library (its rows use this file's generated folders and rig)

#[path = "library_export_tests.rs"]
mod export_rows; // the brief LIBEXPORT: export from the Library (its rows use this file's generated folders and rig)

#[path = "xmp_catch_up_tests.rs"]
mod xmp_rows; // the brief ROWXMP: the sidecar switch over the Library and several folders (this file's folders and rig)

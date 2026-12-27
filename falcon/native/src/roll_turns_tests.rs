//! Turning photos in the Library (`roll_turns.rs`, `library_rotations.rs`; the brief LTURN, 24 November 2026): R and
//! Shift+R in the roll, the photo view on several folders, Undo and Redo, Apply and Discard rotations over the Library,
//! the close's Library part and a quit during a Library job. A child module of `roll_marks_tests.rs` (its generated
//! folders and rig: the real roll and the real manager over real files in the temp folder). The printable-key handler
//! is `main.rs`'s closure, which the rig never installs: [`turn_keys`] installs the same lookup and the same Library arm
//! as `keyboard.rs` (the mark keys, then `turn_of_action` and `turn_key`). The Library's Apply and Discard run on a
//! [`Win`]: the window's pieces `library_rotations::with_window` hands them in the app, here a row's own. Each row names
//! the edit that makes it fail.
use super::*;
use crate::{library_rotations as lr, roll_view::TurnsPhotoSide, support::RotState};
use std::collections::BTreeMap;

/// `main.rs`'s printable-key handler's Library arm, as `keyboard.rs` has it: the mark keys, then R and Shift+R; and the
/// roll's voice (`library_bridge.rs` sets it to the app's short notification), here the notification's text.
fn turn_keys(rig: &Rig) {
    crate::roll_view::choice::set_voice(crate::roll_view::choice::Voice {
        say: Box::new(|a: &ui::MainWindow, t: &str, _| a.set_toast_text(t.into())),
        ask: Box::new(|a: &ui::MainWindow, t: &str| a.set_toast_text(t.into())),
    });
    let (aw, v, n) = (rig.app.as_weak(), rig.view.clone(), rig.notices.clone());
    rig.app.on_key_typed(move |text, repeat| {
        let Some(app) = aw.upgrade() else { return };
        let Some(&(action, _, _)) = crate::ACTIONS.iter().find(|(_, _, d)| *d == text.as_str()) else { return };
        if crate::support::key_repeat_ignored(action, repeat) { return; }
        if app.get_library_mounted() {
            if let Some(ask) = MarkAsk::of_action(action) {
                crate::roll_view::mark_key(&app, &v, ask, &n);
            } else if let Some(quarter) = crate::roll_view::turn_of_action(action) {
                crate::roll_view::turn_key(&app, &v, quarter, &n);
            }
        }
    });
}

/// A RAW + JPEG pair (`pNNNNNN.dng` beside its JPEG): one review name.
fn pair(path: &Path, i: usize) -> Shot {
    Shot { has_raw: true, raw: Some(path.join(format!("p{i:06}.dng"))), ..Real::jpeg(path, i) }
}

/// Row 1 of every folder is a GIF (`p000001.gif`, no file on disk: a probe of it fails).
fn with_gif(path: &Path, i: usize) -> Shot {
    if i != 1 {
        return Real::jpeg(path, i);
    }
    Shot { jpg: Some(path.join(format!("p{i:06}.gif"))), kind: SrcKind::Gif, ..Real::jpeg(path, i) }
}

/// A JPEG whose EXIF says one quarter turn (orientation 6): what Apply can write into (`rotation_handover.rs`'s bytes).
fn jpeg_bytes() -> Vec<u8> {
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1, 0, 34];
    jpeg.extend_from_slice(b"Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0");
    jpeg.extend_from_slice(&[6, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xd9]);
    jpeg
}

/// A 48 × 32 JPEG tagged for portrait display (clockwise EXIF orientation 6).
fn tagged_portrait() -> Vec<u8> {
    let mut bytes = jpeg_bytes();
    bytes.truncate(bytes.len() - 2);
    let pixels = falcon_decode::encode_jpeg_rgb(&vec![128; 48 * 32 * 3], 48, 32, 90).unwrap();
    bytes.extend_from_slice(&pixels[2..]);
    bytes
}

impl Rig {
    /// The roll's folder record of `shoot`.
    fn node(&self, shoot: &str) -> crate::roll_model::Node {
        self.shown().folders.values().find(|n| n.path.ends_with(shoot)).expect("the folder").clone()
    }
    /// The journal's pending turn of a photo (its folder's editing session), 0 when it has none.
    fn journal(&self, shoot: &str, row: u32) -> u8 {
        let node = self.node(shoot);
        crate::library_persistence::sessions().unwrap().borrow().turn_of(node.record.folder, node.record.name(row as usize)).unwrap_or(0)
    }
    /// The turns its folder's review file holds, after the manager's save.
    fn saved_turns(&self, shoot: &str) -> BTreeMap<String, u8> {
        self.save();
        self.tree.saved(shoot).map(|s| s.rotations).unwrap_or_default()
    }
    /// The roll's own index's pending turn of a photo (what its tile and its Review row draw), once the journal's
    /// publication has reached the roll's newest snapshot (also while the roll is parked behind the photo view).
    fn tile_turns(&self, shoot: &str, row: u32, want: u8) -> u8 {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            self.frame();
            let Some(s) = self.view.borrow_mut().snapshot().cloned() else { continue };
            let ix = *s.folders.iter().find(|(_, n)| n.path.ends_with(shoot)).unwrap().0;
            let now = s.pending_turn(PhotoKey { folder: ix, row }).unwrap_or(0);
            if now == want || Instant::now() > end { return now; }
            std::thread::yield_now();
        }
    }
    /// Chooses the photos of these (folder, row) pairs in the roll (Ctrl-click's toggle).
    fn choose(&self, photos: &[(&str, u32)]) {
        let ranks: Vec<usize> = photos.iter().map(|&(shoot, row)| self.rank_of(shoot, row)).collect();
        let mut view = self.view.borrow_mut();
        let s = view.session.as_mut().unwrap();
        let shown = s.shown.clone().unwrap();
        s.choice.sync(&shown);
        for rank in ranks {
            s.choice.toggle(&shown, shown.order.photos[rank]);
        }
    }
}

/// The bytes the photo view on one folder writes into the folder's review file when the photo `name` carries one
/// quarter turn right (THE REFERENCE: `RotState::rotate` on the folder's own row, then the one shared save,
/// `support::save_row`), for the same photos and no marks.
fn photo_view_bytes(node: &crate::roll_model::Node, name: &str) -> Vec<u8> {
    let shots = node.record.shots(&node.path);
    let table = Rc::new(crate::folder_table::FolderTable::new());
    table.land_open(node.path.to_str().unwrap(), false);
    let rot = RotState::in_table(true, table.clone());
    let idx = shots.iter().position(|s| s.name == name).unwrap();
    rot.rotate(&rot.key(name), idx, 1);
    let row = table.row();
    let (ratings, marks) = (vec![0i32; shots.len()], vec![0u8; shots.len()]);
    let bytes = RefCell::new(Vec::new());
    crate::support::save_row(crate::support::SaveReason::Quitting, &crate::support::RowView {
        row: &row, shots: &shots, folders: crate::identity::ListFolders::One(row.folder), ratings: &ratings, marks: &marks,
        xmp_sync: false,
    }, |_, b| { *bytes.borrow_mut() = b; Ok(()) });
    bytes.into_inner()
}

/// R AND SHIFT+R IN THE ROLL, on the outlined photo, through the real key ladder: R turns the photo a quarter right in
/// ITS folder's journal; its folder's review file then holds byte for byte what the photo view on that folder writes for
/// the same turn of the same photo; the RAW + JPEG pair turns together (one entry, its review name); the same-named
/// photo of the other folder is untouched; the roll's own tile follows the journal; a turn of the photo the person is
/// looking at says nothing; Shift+R turns it back.
///
/// FALSIFIER (run red, `redA`): `roll_turns.rs`, `turn_key`: `turn_one(app, &target, -quarter, ..)` (the journal holds
/// 3).
#[test]
fn turn_keys_turn_the_outlined_photo_in_its_own_folder_as_the_photo_view_writes_it() {
    let rig = Rig::over(Real::with(&["a", "b"], 3, pair));
    turn_keys(&rig);
    rig.outline(rig.rank_of("a", 0));
    rig.key("r");
    assert_eq!(rig.journal("a", 0), 1, "a quarter turn right in its folder's journal");
    assert_eq!(rig.saved_turns("a"), BTreeMap::from([("p000000".to_owned(), 1)]), "ONE entry: the pair turns together");
    assert!(rig.tree.saved("b").is_none(), "the same-named photo of the other folder untouched");
    let written = fs::read(crate::support::review_write_target(&rig.tree.root.join("a"))).unwrap();
    assert_eq!(written, photo_view_bytes(&rig.node("a"), "p000000"), "byte for byte the photo view's write");
    assert_eq!(rig.tile_turns("a", 0, 1), 1, "the roll's tile follows the journal");
    assert!(rig.app.get_toast_text().is_empty() && rig.notices.borrow().is_empty(), "a turn of the outlined photo says nothing");
    rig.key("R");
    assert_eq!(rig.journal("a", 0), 0, "Shift+R turns it back");
    assert_eq!(rig.saved_turns("a"), BTreeMap::new());
}

/// P15: THE OUTLINED TILE NOT IN VIEW. After the wheel took the roll away from the outline, R brings the tile into view
/// (the roll moves just enough, as an arrow key does) and turns nothing; the next press turns it.
///
/// FALSIFIER (run red, `redB`): `roll_marks.rs`, `key_target`: drop the `just_enough` arm (the first press turns).
#[test]
fn a_turn_key_first_brings_an_outlined_tile_out_of_view_into_view() {
    let rig = Rig::new(&["a", "b", "c"], 40);
    turn_keys(&rig);
    rig.outline(0);
    for _ in 0..40 {
        wheel(&rig.app, -120.0, i_slint_core::input::TouchPhase::Cancelled);
        rig.frame();
    }
    let pos = rig.view.borrow().pos(&rig.app);
    assert!(pos > 400.0, "the roll was moved away from the first row ({pos})");
    rig.key("r");
    assert_eq!(rig.journal("a", 0), 0, "not turned: the tile was not in view");
    assert!(rig.view.borrow().pos(&rig.app) < pos, "the roll came back to the outlined tile");
    rig.key("r");
    assert_eq!(rig.journal("a", 0), 1, "the next press turns it");
}

/// P14: ON MONTHS (cards, no tiles) R does nothing and says nothing, with or without a selection made on the tiles
/// before (the Review panel closed).
///
/// FALSIFIER (run red, `redB`): `roll_turns.rs`, `turn_group_with`: the empty group's early return never taken (the
/// empty group says "Nothing rotated").
#[test]
fn turn_keys_on_months_do_nothing_and_say_nothing() {
    use crate::roll_model::{Cut, TimelineLevel};
    let rig = Rig::new(&["a"], 4);
    turn_keys(&rig);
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
    rig.outline(rig.rank_of("a", 1));
    rig.app.invoke_roll_pick_level(2);
    settle("Months", &|s| s.cut == Cut::Timeline(TimelineLevel::Months));
    rig.key("r");
    assert_eq!(rig.journal("a", 1), 0, "nothing turned on Months");
    rig.app.invoke_roll_pick_level(0);
    settle("the photo tiles", &|s| s.cut == Cut::Timeline(TimelineLevel::AllPhotos));
    rig.choose(&[("a", 2)]);
    rig.app.invoke_roll_pick_level(2);
    settle("Months again", &|s| s.cut == Cut::Timeline(TimelineLevel::Months));
    rig.key("r");
    assert_eq!((rig.journal("a", 1), rig.journal("a", 2)), (0, 0), "nothing turned: the selection is not seen on Months");
    assert!(rig.app.get_toast_text().is_empty() && rig.notices.borrow().is_empty(), "and nothing said");
}

/// A GROUP ACROSS TWO FOLDERS: with two photos chosen, one in each folder, R turns both as ONE action and says the photo
/// view's counted sentence; ONE Ctrl+Z takes both back (the group's counted sentence, nothing moves); ONE Ctrl+Y puts
/// both back. Then one photo's turn: its Ctrl+Z moves the outline to it (P4).
///
/// FALSIFIER (run red, `redA`): `roll_turns.rs`, `turn_group_with`: `library_marks::turn(.., false)` (recorded as one
/// photo: the Undo says no counted sentence).
#[test]
fn a_group_turn_across_two_folders_is_one_undo_and_one_redo() {
    let rig = Rig::new(&["a", "b"], 3);
    turn_keys(&rig);
    rig.outline(rig.rank_of("a", 0));
    rig.choose(&[("a", 1), ("b", 2)]);
    rig.key("r");
    assert_eq!((rig.journal("a", 1), rig.journal("b", 2), rig.journal("a", 0)), (1, 1, 0), "the chosen photos turned, each in its folder");
    assert_eq!(rig.app.get_toast_text().as_str(), "Rotated 2 photos right", "the photo view's counted sentence");
    rig.ctrl("z", false);
    assert_eq!((rig.journal("a", 1), rig.journal("b", 2)), (0, 0), "ONE Undo took both back");
    assert_eq!(rig.app.get_toast_text().as_str(), "Rotation reverted on 2 photos");
    assert_eq!(rig.current(), Some(rig.rank_of("a", 0)), "a group's Undo moves nothing");
    rig.ctrl("y", false);
    assert_eq!((rig.journal("a", 1), rig.journal("b", 2)), (1, 1), "ONE Redo put both back");
    rig.choose(&[("a", 1), ("b", 2)]); // the selection ends
    rig.outline(rig.rank_of("b", 1));
    rig.key("R");
    assert_eq!(rig.journal("b", 1), 3, "Shift+R: a quarter turn left");
    rig.outline(0);
    rig.ctrl("z", false);
    assert_eq!(rig.journal("b", 1), 0, "Ctrl+Z took the one turn back");
    assert_eq!(rig.current(), Some(rig.rank_of("b", 1)), "and the outline went to its photo (P4)");
}

/// THE ANIMATED-GIF CHECK FOR A TILE: a selection skips a GIF still only in the cloud WITHOUT reading it (the injected
/// placeholder check stands in for a real placeholder: the GIF's file does not exist, so a probe would fail and say
/// "couldn't be checked"), turns the rest as one action and says the photo view's sentence with the cloud clause; the
/// same GIF on its own (the one-photo door may read its file) is probed, fails, is refused with the photo view's words
/// and turns nothing. A GIF proven animated dims the Library menu's single Rotate row only: `proven_animated`.
///
/// FALSIFIER (run red, `redA`): `main.rs`, `rotate_verdict`: drop the `RotDoor::Selection && is_cloud_placeholder` arm
/// (the GIF is probed: "couldn't be checked" in place of the cloud clause).
#[test]
fn a_selection_skips_a_cloud_only_gif_unread_and_one_photo_is_refused_with_the_photo_view_s_words() {
    let rig = Rig::over(Real::with(&["a"], 3, with_gif));
    turn_keys(&rig);
    let anim: Rc<RefCell<crate::tick::AnimatedGifs>> = Rc::default();
    crate::roll_view::wire_turns_photo(TurnsPhotoSide { anim: anim.clone(), mirror: Box::new(|_| {}) });
    let shown = rig.shown();
    let selection = shown.fixture_marks(&[shown.order.photos[rig.rank_of("a", 0)], shown.order.photos[rig.rank_of("a", 1)]]);
    let marked = crate::roll_view::turns::turn_group_with(&rig.app, selection, 1, &rig.notices, &|_| true).expect("turned");
    assert_eq!(marked.turned.len(), 1, "the JPEG turned, the cloud-only GIF skipped");
    assert_eq!((rig.journal("a", 0), rig.journal("a", 1)), (1, 0));
    assert_eq!(rig.app.get_toast_text().as_str(), crate::support::bulk_rotate_sentence(1, true, 0, 0, 1), "with the cloud clause");
    let node = rig.node("a");
    assert_eq!(anim.borrow().verdict_named(node.record.folder, "p000001"), None, "never read: no verdict was learnt");
    rig.outline(rig.rank_of("a", 1));
    rig.key("r");
    assert_eq!(rig.journal("a", 1), 0, "the GIF that could not be checked is refused");
    assert_eq!(rig.app.get_toast_text().as_str(), crate::support::refusal_with_subject(crate::support::ANIMATED_ROTATE_UNREADABLE, None));
    anim.borrow_mut().note_named(node.record.folder, "p000002", true);
    assert!(crate::roll_view::turns::proven_animated(node.record.folder, "p000002"), "a proven animated GIF dims the single row");
    assert!(!crate::roll_view::turns::proven_animated(node.record.folder, "p000001"), "an unproven one does not");
}

/// The photo view's side as `rotation_controls::wire` registers it, over a row's own turn state and list, with an
/// invalidator that records each place and the display turn it found there (risk R7: the turn is set first).
struct PhotoTurns {
    rot: Rc<RotState>,
    invalidated: Rc<RefCell<Vec<(usize, u8)>>>,
}
fn photo_turns(list: &Arc<Mutex<crate::identity::LiveList>>) -> PhotoTurns {
    let rot = Rc::new(RotState::new(true));
    let invalidated: Rc<RefCell<Vec<(usize, u8)>>> = Rc::default();
    let (r, l, i) = (rot.clone(), list.clone(), invalidated.clone());
    crate::roll_view::wire_turns_photo(TurnsPhotoSide {
        anim: Rc::default(),
        mirror: Box::new(move |turned| {
            crate::rotation_controls::show_library_turns(&r, &l, turned, &|place| i.borrow_mut().push((place, r.delta_of(place))));
        }),
    });
    PhotoTurns { rot, invalidated }
}

/// THE PHOTO VIEW ON SEVERAL FOLDERS: a turn of one of its photos goes through the Library's manager into ITS folder
/// (the same-named photo of the other folder untouched); the photo view's display turn (what the stage and the strip
/// compose from) is set BEFORE that place's pictures are invalidated (risk R7); the roll's tile follows the journal; a
/// group of two folders is ONE action and ONE Undo, whose single step says "Rotation restored". Coming back after a turn
/// made in the roll, the parked photo view shows it turned.
///
/// FALSIFIER (run red, `redA`): `rotation_controls.rs`, `show_library_turns`: invalidate before `show_turn` (the
/// recorder finds the old turn).
#[test]
fn the_photo_view_on_several_folders_turns_each_photo_in_its_own_folder_and_shows_it() {
    let rig = Rig::new(&["a", "b"], 3);
    let photo = Photo::over(&rig);
    let side = photo_turns(&photo.list);
    library(&rig.app, false);
    let notices = RefCell::new(Vec::new());
    let (pa, pb) = (photo.position("a", "p000002"), photo.position("b", "p000001"));
    let one = crate::roll_view::photo_view_turn(&photo.list, &photo.store, &[pb], 1, false, &notices).expect("turned");
    assert_eq!(one.turned.len(), 1);
    assert_eq!((rig.journal("b", 1), rig.journal("a", 1)), (1, 0), "in its own folder; the same-named photo untouched");
    assert_eq!(side.rot.delta_of(pb), 1, "the photo view's display turn");
    assert_eq!(side.invalidated.borrow().as_slice(), [(pb, 1)], "its pictures invalidated AFTER the turn was set (R7)");
    assert_eq!(rig.tile_turns("b", 1, 1), 1, "the roll's tile follows the journal");
    let group = crate::roll_view::photo_view_turn(&photo.list, &photo.store, &[pa, pb], -1, true, &notices).expect("turned");
    assert_eq!(group.turned.len(), 2, "ONE action over two folders");
    assert_eq!((side.rot.delta_of(pa), side.rot.delta_of(pb)), (3, 0));
    let shown = RefCell::new(Vec::new());
    let undo = || crate::transfers::library_undo_shown(&rig.app, true, &rig.view, &photo.list, &notices, &Cell::new(false), &Cell::new(0), "",
        &|i, s: &str| shown.borrow_mut().push((i, s.to_owned())), &photo.store, 0);
    undo();
    assert_eq!((side.rot.delta_of(pa), side.rot.delta_of(pb)), (0, 1), "ONE Undo took the group back in both folders");
    assert!(shown.borrow().is_empty(), "a group moves nothing");
    assert_eq!(rig.app.get_toast_text().as_str(), "Rotation reverted on 2 photos");
    undo();
    assert_eq!(side.rot.delta_of(pb), 0, "the single turn taken back");
    assert_eq!(shown.borrow().as_slice(), [(pb, "Rotation restored".to_owned())], "the photo view's words for a turn's step");
    // Back in the Library, a turn by key; the parked photo view shows it at once.
    library(&rig.app, true);
    turn_keys(&rig);
    rig.outline(rig.rank_of("a", 2));
    rig.key("r");
    assert_eq!(side.rot.delta_of(pa), 1, "the parked photo view's display turn follows the roll's turn");
    assert!(notices.borrow().is_empty());
}

/// A row's own window pieces for the Library's Apply and Discard (`library_rotations::Window`): the confirm dialog of
/// the booted window, the roll, a busy flag whose start refuses while it is held (as `transfers::begin`), the result
/// channel, the photo view's turn state over a list, its history, and recorders.
struct Win {
    state: lr::State,
    busy: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    applying: Arc<AtomicBool>,
    result: Mutex<Option<crate::support::OpResult>>,
    said: RefCell<Vec<String>>,
    side: PhotoTurns,
    list: Arc<Mutex<crate::identity::LiveList>>,
    meta: crate::meta::PerShotMeta,
    history: RefCell<crate::support::UndoRedo>,
    /// The count's placeholder check: no file only in the cloud, unless a row says otherwise.
    cloud: crate::library_saving::rotations::CloudCheck,
}
impl Win {
    fn new(list: &Arc<Mutex<crate::identity::LiveList>>) -> Self {
        Self {
            state: lr::State::default(), busy: Arc::default(), cancel: Arc::default(), applying: Arc::default(),
            result: Mutex::new(None), said: RefCell::default(), side: photo_turns(list), list: list.clone(),
            meta: crate::meta::PerShotMeta::new(0), history: RefCell::default(), cloud: Arc::new(|_| false),
        }
    }
    fn with<R>(&self, rig: &Rig, act: impl FnOnce(&lr::Window<'_>) -> R) -> R {
        // `transfers::begin`'s two effects a row reads: the busy flag taken (refused while held), the dialog closed.
        let begin = |_: Option<&str>| {
            let started = !self.busy.swap(true, Ordering::SeqCst);
            if started { rig.app.set_confirm_kind(0); }
            started
        };
        let say = |text: &str| self.said.borrow_mut().push(text.to_owned());
        let invalidated = self.side.invalidated.clone();
        let rot = self.side.rot.clone();
        let invalidate = move |place: usize| invalidated.borrow_mut().push((place, rot.delta_of(place)));
        let confirm = crate::test_rig::confirm_state();
        act(&lr::Window {
            app: &rig.app, state: &self.state, confirm: &confirm, roll: &rig.view, busy: &self.busy, cancel: &self.cancel,
            applying: &self.applying, result: &self.result, begin: &begin, say: &say, rot: &self.side.rot, shots: &self.list,
            meta: &self.meta, history: &self.history, invalidate: &invalidate, touched: &|| {}, cloud: &self.cloud,
        })
    }
    /// The tick's step until `done`, at most 20 seconds.
    fn until(&self, rig: &Rig, what: &str, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            self.with(rig, lr::step);
            rig.frame();
            if done(self) { return; }
            assert!(Instant::now() < end, "never: {what}");
            std::thread::yield_now();
        }
    }
    fn line(&self) -> Option<String> {
        self.result.lock().unwrap().as_ref().map(|r| r.0.clone())
    }
}

/// Two folders' first photos turned in the roll (real JPEGs to write into), the photo view on both folders parked.
fn two_turned() -> (Rig, Photo, Win) {
    let rig = Rig::new(&["a", "b"], 2);
    for shoot in ["a", "b"] {
        fs::write(rig.tree.root.join(shoot).join("p000000.jpg"), jpeg_bytes()).unwrap();
        fs::write(rig.tree.root.join(shoot).join("p000001.jpg"), jpeg_bytes()).unwrap();
    }
    let photo = Photo::over(&rig);
    // The job's checkpoints in the generated tree, never the person's settings folder.
    crate::library_saving::rotations::generated_checkpoint_root(
        &mut crate::library_persistence::sessions().unwrap().borrow_mut(), rig.tree.root.join("checkpoints"));
    let win = Win::new(&photo.list);
    turn_keys(&rig);
    for shoot in ["a", "b"] {
        rig.outline(rig.rank_of(shoot, 0));
        rig.key("r");
    }
    rig.app.set_sel_open(true);
    (rig, photo, win)
}

/// Install the real dialog answer over the rig's window pieces. The rig has no GPU or
/// background decoders, so its Settings callback publishes just the display mirror.
fn auto_off(rig: Rig, win: Win) -> (Rc<Rig>, Rc<Win>) {
    let (rig, win) = (Rc::new(rig), Rc::new(win));
    let rot = win.side.rot.clone();
    rot.auto.set(false);
    rig.app.set_auto_orient(false);
    rig.app.on_set_auto_orient(move |on| rot.auto.set(on));
    let (view, state) = (Rc::downgrade(&rig), Rc::downgrade(&win));
    rig.app.on_rotation_review_answer(move |yes| {
        state.upgrade().unwrap().with(&view.upgrade().unwrap(), |w| lr::review::answer(w, yes));
    });
    (rig, win)
}

/// The former photo plan wrote two turns for a portrait displayed with one. Adding
/// rather than subtracting the saved turn here also loses the second photo's chosen angle.
#[test]
fn auto_off_photo_preserves_the_preview_and_needs_another_apply() {
    use crate::identity::{LiveList, ShotIndex};
    let rig = Rig::new(&["a"], 3);
    library(&rig.app, false);
    let dir = rig.tree.root.join("a");
    let table = Rc::new(crate::folder_table::FolderTable::new());
    let row = table.land_open(dir.to_str().unwrap(), false);
    let shots = Arc::new(vec![Real::jpeg(&dir, 0), Real::jpeg(&dir, 1), pair(&dir, 2)]);
    // The third photograph has an XMP orientation on its RAW member. No RAW pixels are decoded.
    let raw = shots[2].raw.as_ref().unwrap();
    let raw_sidecar = falcon_decode::sidecar_path_for(raw, true);
    let xmp = br#"<rdf:Description tiff:Orientation="8"/>"#;
    fs::write(raw, b"generated RAW placeholder").unwrap();
    fs::write(&raw_sidecar, xmp).unwrap();
    let index = Arc::new(ShotIndex::first(3).owned_by(row.folder));
    let list = Arc::new(Mutex::new(LiveList::new(shots.clone(), index.clone())));
    let mut win = Win::new(&list);
    win.side.rot = Rc::new(RotState::in_table(false, table));
    let (rig, win) = auto_off(rig, win);
    let rot = &win.side.rot;
    rot.set_raw_mode(true);
    rig.app.set_grid_open(true);
    crate::support::push_undo(&win.history, 1, index.id_at(0).unwrap(), 0, 0);
    for (i, shot) in shots.iter().enumerate() {
        fs::write(shot.jpg.as_ref().unwrap(), tagged_portrait()).unwrap();
        assert_eq!(falcon_decode::read_orientation(shot, false), Some(6));
        rot.note_base(i, 1);
        rot.rotate(&rot.key(&shot.name), i, if i == 0 { 1 } else { -1 });
        crate::support::push_undo_rot(&win.history, 2 + i as u64, &shot.name, index.id_at(i).unwrap(), 0);
    }
    let ask = || {
        win.with(&rig, lr::review::folder);
        win.until(&rig, "photo question", |_| rig.app.get_confirm_kind() != 0);
        assert_eq!(rig.app.get_confirm_kind(), 12);
        let words = crate::test_rig::confirm_state().published().clone();
        assert!(words.body.contains("2 of 3 photos"), "the RAW is displayed beside the grid dock");
        assert!(words.notices.iter().any(|n| n.contains("1 RAW + image pair")));
    };
    ask();
    rig.app.invoke_confirm_answer(0);
    assert!(!rot.auto.get() && !rig.app.get_auto_orient());
    assert_eq!(rot.count_rotated(), 3);
    assert_eq!(win.history.borrow().top_seq(), Some(4));
    ask();
    rig.app.invoke_confirm_answer(1);
    win.until(&rig, "Auto-orient enabled", |_| rot.auto.get());
    assert!(rig.app.get_auto_orient());
    assert_eq!((rot.effective(0), rot.effective(1), rot.effective(2)), (1, 3, 3));
    assert_eq!(fs::read(&raw_sidecar).unwrap(), xmp);
    assert_eq!(rot.rotations_snapshot(), BTreeMap::from([("p000001".into(), 2)]));
    assert_eq!(win.history.borrow().top_seq(), Some(1), "only the turns were retired");
    for s in shots.iter() {
        let path = s.jpg.as_ref().unwrap();
        assert_eq!(fs::read(path).unwrap(), tagged_portrait());
        assert!(!falcon_decode::sidecar_path_for(path, false).exists());
    }
    let plans = crate::support::rotation_apply_plans(rot, &shots);
    assert_eq!(plans.len(), 1);
    assert!(falcon_decode::apply_rotation(&plans[0].2).ok);
    assert_eq!(falcon_decode::read_orientation(&shots[1], false), Some(8));
}

/// The old Library Apply changed the portrait from tag 6 to 3. Using only a file
/// name here also merges two folders' decisions, and ignoring the sidecar drops both.
#[test]
fn auto_off_library_apply_checks_before_writing() {
    let (rig, photo, win) = two_turned();
    let path = rig.tree.root.join("a/p000000.jpg");
    let second = rig.tree.root.join("b/p000000.jpg");
    for file in [&path, &second] { fs::write(file, tagged_portrait()).unwrap(); }
    let sidecar = falcon_decode::sidecar_path_for(&second, false);
    let text = br#"<rdf:Description tiff:Orientation="3" xmp:Rating="4"/>"#;
    fs::write(&sidecar, text).unwrap();
    let (pa, pb) = (photo.position("a", "p000000"), photo.position("b", "p000000"));
    let (rig, win) = auto_off(rig, win);
    assert_eq!(win.side.rot.effective(pa), 1);
    win.with(&rig, |w| lr::ask(w, true));
    win.until(&rig, "the question", |_| rig.app.get_confirm_kind() != 0);
    assert_eq!(rig.app.get_confirm_kind(), 12);
    let spec = crate::test_rig::confirm_state().published().clone();
    assert_eq!(spec.count, 2);
    assert!(spec.body.contains("1 of 2 photos"));
    assert!(spec.notices.is_empty());
    rig.app.invoke_confirm_answer(1);
    win.until(&rig, "Auto-orient enabled", |_| win.side.rot.auto.get());
    assert_eq!((rig.journal("a", 0), rig.journal("b", 0)), (0, 3));
    assert_eq!((rig.tile_turns("a", 0, 0), rig.tile_turns("b", 0, 3)), (0, 3));
    assert_eq!((win.side.rot.effective(pa), win.side.rot.effective(pb)), (1, 1));
    assert_eq!((rig.saved_turns("a"), rig.saved_turns("b")),
        (BTreeMap::new(), BTreeMap::from([("p000000".into(), 3)])));
    assert!(crate::library_marks::undo_top().is_none());
    assert_eq!(fs::read(&path).unwrap(), tagged_portrait());
    assert_eq!(fs::read(&second).unwrap(), tagged_portrait());
    assert_eq!(fs::read(&sidecar).unwrap(), text);
    assert!(!falcon_decode::sidecar_path_for(&path, false).exists());
    assert!(win.line().is_none());
}

/// A cloud-only sidecar hides an otherwise matching tag. Counting it as local
/// would clear the turn. A changed journal makes the first answer obsolete.
#[test]
fn auto_off_library_leaves_unchecked_turns_and_rejects_a_stale_answer() {
    let (rig, _photo, mut win) = two_turned();
    let cloud = rig.tree.root.join("a/p000000.jpg.xmp");
    win.cloud = Arc::new(move |path| path == cloud);
    let (rig, win) = auto_off(rig, win);
    let ask = || {
        win.with(&rig, |w| lr::ask(w, true));
        win.until(&rig, "the question", |_| rig.app.get_confirm_kind() == 12);
        let spec = crate::test_rig::confirm_state().published().clone();
        assert!(spec.notices.iter().any(|n| n.contains("Couldn’t check 1 photo")));
        assert!(spec.body.contains("1 of 2 photos"));
    };
    ask();
    rig.app.set_confirm_kind(0);
    rig.outline(rig.rank_of("b", 0));
    rig.key("r");
    win.with(&rig, |w| lr::review::answer(w, true));
    win.with(&rig, lr::step);
    assert!(!win.side.rot.auto.get() && !rig.app.get_auto_orient());
    assert_eq!(rig.journal("b", 0), 2);
    rig.key("R");
    ask();
    rig.app.invoke_confirm_answer(1);
    win.until(&rig, "Auto-orient enabled", |_| win.side.rot.auto.get());
    assert_eq!((rig.journal("a", 0), rig.journal("b", 0)), (1, 0));
}

/// THE PANEL'S APPLY ROTATIONS OVER THE LIBRARY: a press counts every folder of the Library off the window thread; the
/// tick asks kind 5 with the LIBRARY's count (not the open folder's `count-rotated`) and the two folders named (the
/// owner's pick, 24 November 2026); the agreement runs the job on the one busy flag; its result writes the photo view's
/// line through the result channel, the journal and the files lose the turns, the photo view's copy follows (its
/// display turns from the journal, then its rebase: the written base, each place invalidated) and the busy flag comes
/// down. While the job holds the busy flag a second press counts nothing.
///
/// FALSIFIERS (run red): `confirm_dialog_core.rs`, `rotations_count`: the window's `count_rotated` always (the dialog
/// says 0; `redA`); `library_rotations.rs`, `finished`: drop the result line (`redC`).
#[test]
fn apply_over_the_library_writes_in_two_folders_and_rebases_the_photo_view() {
    let (rig, photo, win) = two_turned();
    rig.app.set_count_rotated(0); // the open folder's own count: none
    win.with(&rig, |w| lr::ask(w, true));
    win.until(&rig, "the question", |_| rig.app.get_confirm_kind() == 5);
    let spec = crate::test_rig::confirm_state().published().clone();
    assert_eq!(spec.count, 2, "the Library's count of photos");
    assert_eq!(spec.title.as_str(), "rotations in 2 folders → write to photos", "the folders named");
    assert!(spec.notices.is_empty(), "no cloud line: no file is only in the cloud");
    win.with(&rig, |w| lr::answered(w, true));
    assert_eq!(rig.app.get_confirm_kind(), 0, "the agreement closes the dialog");
    assert!(win.busy.load(Ordering::SeqCst), "the job holds the busy flag the close and the quit read");
    assert_eq!(win.said.borrow().as_slice(), ["Applying rotations…"], "the photo view's words as it starts");
    win.with(&rig, |w| lr::ask(w, false));
    win.until(&rig, "the result", |w| w.line().is_some() && !w.busy.load(Ordering::SeqCst));
    assert_eq!(win.line().unwrap(), "rotation apply: 2 written", "the photo view's result line");
    assert_eq!(rig.app.get_confirm_kind(), 0, "the press during the job asked nothing");
    assert_eq!((rig.journal("a", 0), rig.journal("b", 0)), (0, 0), "the journal lost the written turns");
    assert_eq!((rig.saved_turns("a"), rig.saved_turns("b")), (BTreeMap::new(), BTreeMap::new()));
    let (pa, pb) = (photo.position("a", "p000000"), photo.position("b", "p000000"));
    assert_eq!((win.side.rot.delta_of(pa), win.side.rot.delta_of(pb)), (0, 0), "the photo view's copy: no turn left");
    assert!(win.side.rot.base.borrow().get(&pa).is_some(), "rebased: the written base installed");
    assert!(win.side.invalidated.borrow().iter().any(|&(p, t)| p == pa && t == 0), "its pictures invalidated at the new turn");
    assert!(!win.applying.load(Ordering::SeqCst), "the sort rows' switch is down");
}

/// THE PANEL'S DISCARD ROTATIONS OVER THE LIBRARY: kind 4 with the Library's count, its words naming the folders; the
/// agreement discards the turns in both folders, the files untouched; no result line, as the photo view's Discard.
///
/// FALSIFIER (run red, `redB`): `confirm_dialog_core.rs`, the Library's Discard body: "for this folder" (untrue across
/// folders).
#[test]
fn discard_over_the_library_discards_in_two_folders_and_says_nothing() {
    let (rig, photo, win) = two_turned();
    win.with(&rig, |w| lr::ask(w, false));
    win.until(&rig, "the question", |_| rig.app.get_confirm_kind() == 4);
    let spec = crate::test_rig::confirm_state().published().clone();
    assert_eq!((spec.count, spec.title.as_str()), (2, "manual rotations in 2 folders → discard"));
    assert_eq!(spec.body.as_str(), "Removes the manual rotations recorded in these folders — image files are untouched.");
    win.with(&rig, |w| lr::answered(w, false));
    win.until(&rig, "the end", |w| !w.busy.load(Ordering::SeqCst));
    assert_eq!((rig.journal("a", 0), rig.journal("b", 0)), (0, 0), "discarded in both folders");
    assert_eq!(fs::read(rig.tree.root.join("a").join("p000000.jpg")).unwrap(), jpeg_bytes(), "the file untouched");
    assert_eq!(win.line(), None, "no result line");
    assert!(win.said.borrow().is_empty(), "nothing said");
    assert_eq!(win.side.rot.delta_of(photo.position("a", "p000000")), 0, "the photo view's copy follows");
}

/// THE QUESTION'S CLOUD LINE, AND A LIST THAT CHANGED BEFORE THE AGREEMENT: with one turned photo's file still only in
/// the cloud (the injected placeholder check), Apply's question carries the photo view's cloud line for one file; when
/// the Library's list changes between the question and the agreement (the roll goes to the Timeline: a new listing), the
/// agreement writes nothing and the question is asked again over the new list, with the same count and line.
///
/// FALSIFIERS (run red): `library_rotations.rs`, `question`: `String::new()` for the cloud line (`redD`); `answered`:
/// the `ListChanged` arm counts nothing again (the question is not asked again; `redE`).
#[test]
fn the_question_carries_the_cloud_line_and_is_asked_again_when_the_list_changed() {
    let (rig, _photo, mut win) = two_turned();
    let cloud_file = rig.tree.root.join("a").join("p000000.jpg");
    win.cloud = Arc::new(move |p: &Path| p == cloud_file);
    let line = crate::review_selection::cloud_download_notice(1);
    win.with(&rig, |w| lr::ask(w, true));
    win.until(&rig, "the question", |_| rig.app.get_confirm_kind() == 5);
    let spec = crate::test_rig::confirm_state().published().clone();
    assert_eq!(spec.count, 2);
    assert!(spec.notices.iter().any(|n| n.as_str() == line), "the cloud line: {:?}", spec.notices);
    // The roll goes to the Timeline (dates first, as `turn_keys_on_months_do_nothing_and_say_nothing`): a new listing.
    RollView::wire_timeline(&rig.app, &rig.view);
    let snap = rig.shown();
    let dates = snap.order.photos.iter().enumerate()
        .map(|(i, &p)| (p, DateSlot::Known(1_700_000_000 + i as i64 * 86_400), 0)).collect();
    rig.view.borrow().session.as_ref().unwrap().model.dates(dates);
    let end = Instant::now() + Duration::from_secs(20);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.folders.values().all(|n| (0..n.record.len()).all(|i| n.record.date(i) != DateSlot::Unread))) {
        rig.frame();
        assert!(Instant::now() < end, "never: the dates");
    }
    rig.app.invoke_roll_pick_timeline(true);
    let end = Instant::now() + Duration::from_secs(20);
    while !rig.view.borrow().shown_snapshot().is_some_and(|s| s.cut == crate::roll_model::Cut::Timeline(crate::roll_model::TimelineLevel::AllPhotos)) {
        rig.frame();
        assert!(Instant::now() < end, "never: the Timeline");
    }
    win.with(&rig, |w| lr::answered(w, true));
    assert_eq!(rig.app.get_confirm_kind(), 0, "the agreement closed the old question");
    win.until(&rig, "the question asked again", |_| rig.app.get_confirm_kind() == 5);
    let again = crate::test_rig::confirm_state().published().clone();
    assert_eq!(again.count, 2, "the same count over the new list");
    assert!(again.notices.iter().any(|n| n.as_str() == line), "and the same cloud line");
    assert_eq!((rig.journal("a", 0), rig.journal("b", 0), win.line()), (1, 1, None), "nothing written");
    assert!(!win.busy.load(Ordering::SeqCst), "the busy flag is down");
}

/// THE DIALOG'S ONE DISPATCHER ANSWERS THE LIBRARY: told the Library's scope, kind 5's agreement calls
/// `library-rotations-answer(true)` and never the photo view's Apply; told the open folder's (the photo view's own
/// asking), it calls the photo view's.
///
/// FALSIFIER (run red, `redA`): `confirm_dialog_core.rs`, `answer`: `app.invoke_apply_rotations()` for kind 5 whatever
/// its scope.
#[test]
fn the_dialogs_dispatcher_answers_the_library_when_the_library_asked() {
    let app = crate::test_rig::boot(900.0, 700.0);
    let state = crate::test_rig::confirm_state();
    let calls: Rc<RefCell<Vec<String>>> = Rc::default();
    let c = calls.clone();
    app.on_library_rotations_answer(move |apply| c.borrow_mut().push(format!("library {apply}")));
    let c = calls.clone();
    app.on_apply_rotations(move || c.borrow_mut().push("photo view".into()));
    state.tell_library_rotations(3, 2, "");
    crate::test_rig::ask_confirm(&app, crate::confirm_dialog::ConfirmKind::ApplyRotations);
    crate::confirm_dialog::answer(&app, &state, crate::confirm_dialog::Via::Button(1));
    state.tell_apply("");
    crate::test_rig::ask_confirm(&app, crate::confirm_dialog::ConfirmKind::ApplyRotations);
    crate::confirm_dialog::answer(&app, &state, crate::confirm_dialog::Via::Button(1));
    assert_eq!(calls.borrow().as_slice(), ["library true", "photo view"]);
}

/// NO LIBRARY APPLY WHILE ANOTHER FILE OPERATION WRITES (risk R10): while the busy flag is held (the photo view's Apply,
/// a copy or a move holds it), a press counts nothing, and an agreement given before it was taken starts nothing.
///
/// FALSIFIER (run red, `redB`): `library_rotations.rs`, `answered`: the `begin` refusal never taken (the dialog stays,
/// the job runs beside the other).
#[test]
fn no_library_apply_starts_while_another_file_operation_holds_the_busy_flag() {
    let (rig, _photo, win) = two_turned();
    win.with(&rig, |w| lr::ask(w, true));
    win.until(&rig, "the question", |_| rig.app.get_confirm_kind() == 5);
    win.busy.store(true, Ordering::SeqCst); // the photo view's Apply started meanwhile
    win.with(&rig, |w| lr::answered(w, true));
    assert_eq!(rig.app.get_confirm_kind(), 0, "the dialog closed");
    for _ in 0..5 { win.with(&rig, lr::step); }
    assert_eq!((rig.journal("a", 0), win.line()), (1, None), "nothing written, nothing said");
    win.with(&rig, |w| lr::ask(w, true));
    for _ in 0..5 { win.with(&rig, lr::step); rig.frame(); }
    assert_eq!(rig.app.get_confirm_kind(), 0, "a press while it is held counts nothing");
}

/// THE CLOSE'S LIBRARY PART: no roll session, no part (R4); Library turns only, a known count (the reminder shows the
/// Library's number and folders); the open folder inside the roll is never counted twice, outside it is added (R3); a
/// folder whose review data cannot be read alone adds nothing (R5); while the count is still being worked out the close
/// waits, and the tick asks the close again when the wait is over, which then decides on what is known.
///
/// FALSIFIER (run red, `redA`): `library_rotations.rs`, `reminder_count`: `photos + open` inside the roll too (3 + 1).
#[test]
fn the_close_counts_the_library_s_known_turns_once_and_waits_for_a_count_in_progress() {
    use lr::{ClosePart, LibraryClose};
    let ended = Rig::new(&["q"], 1);
    ended.view.borrow_mut().frame(&ended.app, None); // the roll ends: no session
    assert_eq!(lr::close_count(&ended.view), LibraryClose::Absent, "no roll session: no Library part");
    drop(ended);
    let rig = Rig::new(&["a", "b", "c"], 2);
    assert_eq!(lr::close_count(&rig.view), LibraryClose::Known { photos: 0, folders: 0 }, "no turn anywhere");
    turn_keys(&rig);
    for (shoot, row) in [("a", 0), ("b", 1), ("b", 0)] {
        rig.outline(rig.rank_of(shoot, row));
        rig.key("r");
    }
    assert_eq!(lr::close_decision(LibraryClose::Checking, false), None, "still counting: the close waits");
    assert_eq!(lr::close_decision(LibraryClose::Checking, true), Some(ClosePart::Unknown), "the wait over: nothing known");
    assert_eq!(lr::close_decision(LibraryClose::Absent, false), Some(ClosePart::Unknown), "no session: no part, no wait");
    let asked = Rc::new(Cell::new(0));
    let a = asked.clone();
    rig.app.on_close_requested(move || a.set(a.get() + 1));
    let win = Win::new(&Arc::new(Mutex::new(crate::identity::LiveList::new(Arc::default(), Arc::default()))));
    win.state.wait_until(Instant::now() + Duration::from_secs(1));
    win.until(&rig, "the close asked again", |_| asked.get() == 1);
    let part = lr::close_part(&win.state, &rig.view).expect("decided");
    assert_eq!(part, ClosePart::Known { photos: 3, folders: 2 }, "three photos in two folders");
    assert_eq!(lr::reminder_count(part, 0, false), (3, 2), "Library turns only: its number");
    assert_eq!(lr::reminder_count(part, 1, false), (3, 2), "the open folder inside the roll: never counted twice");
    assert_eq!(lr::reminder_count(part, 1, true), (4, 3), "outside it: added, its folder one more");
    assert_eq!(lr::reminder_count(ClosePart::Unknown, 2, false), (2, 1), "nothing known: the open folder's alone");
    // A folder whose review data cannot be read, alone (damaged before the walk reads it). One rig at a time: a rig's
    // drop flushes the window this thread booted last.
    drop(win);
    drop(rig);
    let tree = Real::new(&["z"], 2);
    fs::write(tree.root.join("z").join(SELECTION_FILE), b"{").unwrap();
    let lone = Rig::over(tree);
    lone.frames(10);
    match lr::close_count(&lone.view) {
        LibraryClose::Known { photos, .. } => assert_eq!(photos, 0, "an unreadable folder adds nothing"),
        other => panic!("{other:?}"),
    }
}

/// A QUIT DURING A LIBRARY APPLY (risk R1): the save sequence's step finishes the running job (cancelled after the
/// photo in flight), handles its result as any result (the line, the photo view's copy) and brings the busy flag down,
/// so the boundary wait after it does not wait for it.
///
/// FALSIFIER (run red, `redB`): `library_rotations.rs`, `finish_job`: drop the `finished` call (no result line).
#[test]
fn a_quit_during_a_library_apply_finishes_the_job_and_handles_its_result() {
    let (rig, _photo, win) = two_turned();
    win.with(&rig, |w| lr::ask(w, true));
    win.until(&rig, "the question", |_| rig.app.get_confirm_kind() == 5);
    win.with(&rig, |w| lr::answered(w, true));
    assert!(win.busy.load(Ordering::SeqCst));
    win.with(&rig, lr::finish_job);
    assert!(!win.busy.load(Ordering::SeqCst), "the busy flag is down after the step");
    let line = win.line().expect("the result handled");
    assert!(line.starts_with("rotation apply: "), "{line}");
}

/// "OPEN REVIEW", THE REMINDER'S BUTTON AND ITS ENTER, ONE BODY (the owner's picks of 24 November 2026): with counted
/// turns outside the photo view's list (`rot-reminder-library`, set by the close), it switches to the Library through
/// the title bar's own switch and opens the Review panel there on its Rotated tab; with every counted turn in the photo
/// view's list it opens the photo view's own panel on Rotated; either way it then asks Rust to stand the panel at the
/// turned photo nearest the person's place (`reminder-review-opened`), and the reminder is gone.
///
/// FALSIFIER (run red, `redB`): main_window.slint, `reminder-open-review`: drop the `toolbar-action("library", ..)` line
/// (the panel opens in the photo view).
#[test]
fn open_review_goes_to_the_library_when_counted_turns_lie_outside_the_photo_view() {
    let app = crate::test_rig::boot(1280.0, 800.0);
    app.set_empty_state(false);
    let calls: Rc<RefCell<Vec<String>>> = Rc::default();
    let c = calls.clone();
    app.on_set_filter(move |i| c.borrow_mut().push(format!("set-filter({i})")));
    let c = calls.clone();
    app.on_reminder_review_opened(move || c.borrow_mut().push("reminder-review-opened".into()));
    for (outside, by_enter) in [(true, false), (true, true), (false, true), (false, false)] {
        app.set_library_view(false);
        app.set_sel_open(false);
        app.set_rot_reminder_library(outside);
        app.set_rot_reminder_open(true);
        flush();
        if by_enter {
            crate::test_rig::key(&app, slint::platform::Key::Return);
        } else {
            let button = E::find_by_accessible_label(&app, "Open Review").next().expect("the reminder's Open Review button");
            button.mock_single_click(i_slint_core::items::PointerEventButton::Left);
            flush();
        }
        let how = if by_enter { "Enter" } else { "the button" };
        assert!(!app.get_rot_reminder_open(), "{how}: the reminder is gone");
        assert_eq!(app.get_library_mounted(), outside, "{how}: the Library's panel exactly when turns lie outside");
        assert!(app.get_sel_open(), "{how}: the Review panel is open");
        assert_eq!(calls.borrow_mut().drain(..).collect::<Vec<_>>(), ["set-filter(4)", "reminder-review-opened"], "{how}: on Rotated, then the nearest photo asked");
    }
}

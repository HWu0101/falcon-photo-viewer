//! Export from the Library (`library_export.rs`, `roll_again.rs`, the sheet's switch in `main_window.slint`; the brief
//! LIBEXPORT, 27 November 2026). A child module of `roll_marks_tests.rs` (its generated folders and rig: the real roll
//! over real JPEG files in the temp folder), so the runs write real export folders through the real engine
//! (`library_files::export`). The Library's run is driven on a [`Win`]: the window's pieces `library_export::with_window`
//! hands it in the app, here a row's own. The markup rows boot a bare window. Each row names the edit that makes it fail.
use super::*;
use crate::{
    library_export as le,
    library_files::FileActions,
    raw_export::ExportProgress,
    roll_model::Node,
    support::{OpResult, RawExportPolicy},
    test_rig::{click, mid, rect, rect_of},
    ui,
    transfers::SheetRecipe,
};

#[path = "library_export_fix_tests.rs"]
mod fix_rows; // the brief LIBEXPORTFIX: the review's two required findings (its rows use this file's rig and `Win`)

#[path = "library_export_take_in_tests.rs"]
mod take_in_rows;

#[path = "library_file_ops_tests.rs"]
mod file_rows; // the brief LIBFILES: the Library's file actions on screen (its rows use this file's real disk walk and helpers)

/// A JPEG of `w` x `h` generated pixels.
fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let pixels: Vec<u8> = (0..w * h * 3).map(|p| (p * 13 % 256) as u8).collect();
    falcon_decode::encode_jpeg_rgb(&pixels, w as _, h as _, 90).unwrap()
}

fn write_real_photos(tree: &Real, w: u32, h: u32) {
    let bytes = jpeg(w, h);
    for shoot in &tree.shoots {
        for i in 0..tree.per {
            fs::write(tree.root.join(shoot).join(format!("p{i:06}.jpg")), &bytes).unwrap();
        }
    }
}

/// A real disk walk over generated JPEGs, including any earlier exports specified by the row.
fn disk_rig(shoots: &[&str], per: usize, held: &[&str]) -> Rig {
    disk_rig_with(shoots, per, held, Arc::new(falcon_decode::walk::DiskLister))
}

fn disk_rig_with(shoots: &[&str], per: usize, held: &[&str], lister: Arc<impl Lister>) -> Rig {
    let tree = Real::new(shoots, per);
    write_real_photos(&tree, 48, 32);
    for shoot in held {
        let export = tree.root.join(shoot).join("export");
        fs::create_dir(&export).unwrap();
        let photo = export.join("earlier.jpg");
        fs::write(&photo, jpeg(8, 8)).unwrap();
        assert!(crate::support::save_export_manifest(
            &export,
            BTreeMap::from([("earlier.jpg".into(), crate::support::stat_rec(&photo).unwrap())]),
            BTreeMap::new(),
        ));
    }
    Rig::over_with(tree, shoots.len() * per + held.len(), move |root, width, size| {
        RollModel::start(lister.clone(), root, app_walk_config(), width, size)
    })
}

impl Rig {
    /// Every listed photo written as a real JPEG of `w` x `h`.
    fn real_photos(&self, w: u32, h: u32) {
        write_real_photos(&self.tree, w, h);
    }
    /// Marks these (folder, row) photos with the key `key` (P: pick, X: reject), and saves the marks into the folders'
    /// review files as the app's writer does (a fresh walk reads them there). A first press on an outlined tile out of
    /// view brings it into view; the next marks it.
    fn mark(&self, photos: &[(&str, u32)], key: &str) {
        let bit = if key == "x" { 16 } else { 8 };
        for &(shoot, row) in photos {
            let rank = self.rank_of(shoot, row);
            self.outline(rank);
            for _ in 0..2 {
                if self.bits(rank) & bit != 0 { break; }
                self.key(key);
                self.frames(2);
            }
            assert!(self.bits(rank) & bit != 0, "{shoot}/{row} marked");
        }
        self.save();
    }
    /// Files of an earlier export of these photos, already in their folders' export folders (a run before this one).
    fn exported(&self, photos: &[(&str, u32)]) {
        for &(shoot, row) in photos {
            fs::create_dir_all(self.export_dir(shoot)).unwrap();
            fs::write(self.export_dir(shoot).join(format!("p{row:06}.jpg")), jpeg(8, 8)).unwrap();
        }
    }
    fn export_dir(&self, shoot: &str) -> PathBuf {
        self.tree.root.join(shoot).join("export")
    }
}

/// A row's own window pieces for the Library's export (`library_export::Window`): the confirm dialog of the booted
/// window, the roll, the Library's file actions over the row's own busy flag and progress, the result channel and
/// recorders; the sheet's recipe a small JPEG with no watermark.
struct Win {
    state: le::State,
    result: Mutex<Option<OpResult>>,
    said: RefCell<Vec<String>>,
    /// The engine's count: the app's, or its form with a row's own cloud check.
    prepare: le::Prepare,
    busy: Arc<AtomicBool>,
    progress: Arc<ExportProgress>,
    actions: Rc<FileActions>,
    /// The switch "Include rejected" as the press reads it.
    long: u32,
}
impl Win {
    fn new() -> Self {
        let (busy, progress) = (Arc::new(AtomicBool::new(false)), Arc::new(ExportProgress::default()));
        let actions = crate::library_files::install(
            crate::file_queue::FileQueue::new(), busy.clone(), Arc::default(), Rc::default(), progress.clone(), Rc::new(|_, _| {}),
        );
        Self {
            state: le::State::default(), result: Mutex::new(None), said: RefCell::default(), prepare: crate::library_files::export::prepare_export,
            busy, progress, actions, long: 320,
        }
    }
    fn with<R>(&self, rig: &Rig, act: impl FnOnce(&le::Window<'_>) -> R) -> R {
        let long = self.long;
        let recipe = move || Some(SheetRecipe {
            long, quality: 80, wm: None, fmt: falcon_decode::WebFormat::Jpeg, raw_policy: RawExportPolicy::Skip, suffix: None,
        });
        let say = |text: &str| self.said.borrow_mut().push(text.to_owned());
        let confirm = crate::test_rig::confirm_state();
        act(&le::Window {
            app: &rig.app, state: &self.state, confirm: &confirm, roll: &rig.view, actions: Some(self.actions.clone()),
            prepare: self.prepare, recipe: &recipe, auto_orient: true, result: &self.result, say: &say,
        })
    }
    /// The tick (the roll's frame, then the export's step; the busy flag re-read as the app's notices step does) until
    /// `done`, at most 30 seconds.
    fn until(&self, rig: &Rig, what: &str, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            rig.frame();
            self.with(rig, le::step);
            rig.app.set_sel_busy(self.busy.load(Ordering::SeqCst));
            flush();
            if done(self) { return; }
            assert!(Instant::now() < end, "never: {what} (the run stands at {})", self.state.stage_name());
            std::thread::yield_now();
        }
    }
    fn line(&self) -> Option<String> {
        self.result.lock().unwrap().as_ref().map(|r| r.0.clone())
    }
    /// The result's "Show" folder (the folder whose export folder it opens).
    fn origin(&self) -> Option<String> {
        self.result.lock().unwrap().as_ref().and_then(|r| r.3.clone())
    }
}

/// The Library with the Review panel open on Picks, the given photos picked, real JPEGs, the panel's list made and the
/// facts published.
fn picked(shoots: &[&str], per: usize, picks: &[(&str, u32)]) -> (Rig, Win) {
    let rig = Rig::new(shoots, per);
    rig.real_photos(48, 32);
    picked_over(rig, picks)
}

fn picked_over(rig: Rig, picks: &[(&str, u32)]) -> (Rig, Win) {
    rig.mark(picks, "p");
    rig.app.set_sel_open(true);
    rig.app.set_filter_mode(1);
    let win = Win::new();
    let want = picks.len() as i32;
    win.until(&rig, "the panel's list and its count", |_| rig.app.get_lib_count_out_col1() == want);
    (rig, win)
}

/// THE BUTTON'S COUNT IS THE LIBRARY'S, PER TAB, AND THE REJECTED SWITCH: over the Library the Review panel's Export
/// counts the LIBRARY panel's list of the open tab (not the photo view's `count-out-col1`, here 0): Picks counts the
/// picks of both folders; Reviewed counts every marked photo minus the rejected one, which the switch's row names
/// (counted before it is left out) and brings back when on; the Rejects tab counts nothing ("Nothing to export").
///
/// FALSIFIERS (run red): `library_export.rs`, `members`: the reject filter dropped (Reviewed counts 3: `redA`);
/// `publish`: `ranks.len()` for the count (Rejects counts 1: `redB`).
#[test]
fn the_export_button_counts_the_library_panel_s_list_of_each_tab() {
    let (rig, win) = picked(&["a", "b"], 2, &[("a", 0), ("b", 1)]);
    rig.mark(&[("a", 1)], "x");
    assert_eq!(rig.app.get_count_out_col1(), 0, "the photo view's own count stays its own");
    assert!(rig.app.get_review_lib_export(), "the button is on over the Library");
    win.until(&rig, "Picks: the two picks", |_| rig.app.get_lib_count_out_col1() == 2);
    assert!(rig.app.get_lib_export_split(), "two shoots under the top folder: two places");
    rig.app.set_filter_mode(0);
    win.until(&rig, "Reviewed", |_| rig.app.get_lib_out_reject_count() == 1);
    assert_eq!(rig.app.get_lib_count_out_col1(), 2, "the rejected photo left out by default");
    assert_eq!(rig.app.get_lib_out_include_label().as_str(), "Include 1 rejected photo?");
    rig.app.set_export_open(true);
    flush(); // the sheet's open resets the switch to its default
    rig.app.set_include_rejects(true);
    win.until(&rig, "the rejected photo included", |_| rig.app.get_lib_count_out_col1() == 3);
    rig.app.set_export_open(false);
    rig.app.set_filter_mode(2);
    win.until(&rig, "Rejects", |_| rig.app.get_lib_count_out_col1() == 0);
}

/// Fixture listings: the top folder `0` with `top` photos, and child folders with these counts.
fn fixture(top: usize, children: &[usize]) -> Arc<RollSnapshot> {
    let shots = |n: usize, dir: &Path| (0..n).map(|i| Real::jpeg(dir, i)).collect::<Vec<_>>();
    let root = PathBuf::from("X:/library/Trip 2026");
    let mut folders = std::collections::BTreeMap::from([(0, Node::saving_fixture(0, root.clone(), &shots(top, &root)))]);
    for (i, &n) in children.iter().enumerate() {
        let dir = root.join(format!("Day{}", i + 1));
        let mut node = Node::saving_fixture(i as u32 + 1, dir.clone(), &shots(n, &dir));
        node.parent = Some(0);
        folders.insert(i as u32 + 1, node);
    }
    Arc::new(RollSnapshot::mark_fixture(folders))
}

/// WHEN THE SWITCH SHOWS, AND THE SENTENCES FOR EACH PLACE: every photo directly in the top folder: one place, no
/// switch, today's sentence; photos in ONE subfolder: still two places (that folder's export folder, or the top
/// folder's), the switch shows; several folders: the sentences name the top folder and the number of folders.
///
/// FALSIFIER (run red, `redC`): `library_export.rs`, `split_of`: "more than one folder" (`folders_of(..).len() > 1`) in
/// place of "outside the top folder" (the one-subfolder case shows no switch).
#[test]
fn the_switch_shows_only_when_the_two_places_differ_and_the_sentences_name_each_place() {
    let jpg = falcon_decode::WebFormat::Jpeg;
    let all = |s: &RollSnapshot| (0..s.order.photos.len()).collect::<Vec<_>>();
    let top = fixture(3, &[]);
    let f = le::facts(&top, &all(&top), 1, false, jpg);
    assert!(!f.split, "every photo in the top folder: one place");
    assert_eq!((f.count, f.sentence_one.as_str(), f.sentence_each.as_str()),
        (3, "picks → export copies → export folder", "picks → export copies → export folder"), "today's sentence");
    let one = fixture(0, &[2]);
    let f = le::facts(&one, &all(&one), 1, false, jpg);
    assert!(f.split, "one subfolder: its export folder or the top folder's, two places");
    assert_eq!(f.sentence_each, "picks → export copies → the export folder of each photo's own folder (1 folder)");
    let many = fixture(1, &[2, 2, 1]);
    let f = le::facts(&many, &all(&many), 1, false, jpg);
    assert!(f.split);
    assert_eq!(f.sentence_one, "picks → export copies → one export folder in Trip 2026");
    assert_eq!(f.sentence_each, "picks → export copies → the export folder of each photo's own folder (4 folders)");
    assert_eq!(f.description_one, "Pick a preset below — Export renders the picks with it into one export folder in Trip 2026, converted to JPG and sRGB for web & social.");
    assert_eq!(f.description_each, "Pick a preset below — Export renders the picks with it into the export folder of each photo's own folder, converted to JPG and sRGB for web & social.");
    let f = le::facts(&many, &[1], 5, false, jpg);
    assert_eq!(f.sentence_each, "selected photo → export copies → the export folder of its own folder", "one photo: its own folder");
}

/// THE RUN INTO EACH PHOTO'S OWN EXPORT FOLDER, END TO END, AND THE FRESH WALK THAT KEEPS THE PLACE: the press counts
/// on a worker, no question (none of these files exists yet, nothing only in the cloud), the engine runs on the busy flag, both
/// folders' export folders receive their picks, the result line names the set and how many folders received files,
/// "Show" opens the FIRST folder's export folder. Both folders were already held, so the result asks for one fresh walk,
/// and after it the roll stands where
/// it stood, the outline on the same photo and the choice chosen again.
///
/// FALSIFIERS (run red): `library_export.rs`, `finished`: `run.folders.last()` for "Show" (`redD`); `roll_again.rs`,
/// `take_again` returns at once (the roll is back at its top and the choice is gone: `redE`).
#[test]
fn a_run_into_each_folder_writes_both_folders_says_so_and_keeps_the_place_after_the_fresh_walk() {
    let (rig, win) = picked_over(disk_rig(&["a", "b", "c"], 40, &["a", "c"]), &[("a", 3), ("c", 5)]);
    rig.app.set_lib_export_dest(1);
    // A place in the middle of the roll, a photo outlined and one chosen.
    rig.app.invoke_roll_seek(0.5);
    rig.frames(3);
    rig.outline(rig.rank_of("b", 7));
    {
        let mut view = rig.view.borrow_mut();
        let s = view.session.as_mut().unwrap();
        let shown = s.shown.clone().unwrap();
        s.choice.sync(&shown);
        s.choice.toggle(&shown, PhotoKey { folder: shown.order.photos[rig_rank(&shown, "b", 9)].folder, row: 9 });
    }
    rig.frames(2);
    let pos_before = rig.view.borrow().pos(&rig.app);
    assert!(pos_before > 100.0, "the roll stands in its middle ({pos_before})");
    let sessions = rig.view.borrow().cancelled;
    let walks = WALKS_AGAIN.with(Cell::get);
    win.with(&rig, le::go);
    win.until(&rig, "the result", |w| w.line().is_some());
    assert_eq!(rig.app.get_confirm_kind(), 0, "no question: nothing existed, nothing only in the cloud");
    assert!(rig.export_dir("a").join("p000003.jpg").is_file() && rig.export_dir("c").join("p000005.jpg").is_file());
    assert!(!rig.export_dir("b").exists(), "no photo of b: no export folder there");
    assert_eq!(win.line().unwrap(), "Exported 2 picks into the export folders of 2 folders");
    assert_eq!(win.origin().unwrap(), rig.tree.root.join("a").display().to_string(), "Show: the first folder's");
    assert_eq!(win.said.borrow().as_slice(), ["Exporting 2 picks…"], "the photo view's words as it starts");
    assert_eq!(rig.app.get_web_progress_run_title().as_str(), "Exporting 2 picks", "the card's title");
    assert_eq!(rig.view.borrow().cancelled, sessions + 1, "the result asked for a fresh walk");
    rig.until(124);
    rig.frames(3);
    let pos_after = rig.view.borrow().pos(&rig.app);
    assert!((pos_after - pos_before).abs() < 0.5, "the roll stands where it stood ({pos_before} → {pos_after})");
    assert_eq!(rig.current(), Some(rig.rank_of("b", 7)), "the outline on the same photo");
    let view = rig.view.borrow();
    let s = view.session.as_ref().unwrap();
    let shown = s.shown.as_ref().unwrap();
    assert_eq!(s.choice.len(), 1, "the choice chosen again");
    assert!(s.choice.contains(shown, shown.order.photos[rig_rank(shown, "b", 9)]));
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks + 1);
}

/// A photo's rank in `shown` by its folder's last part and its row.
fn rig_rank(shown: &RollSnapshot, shoot: &str, row: u32) -> usize {
    let ix = *shown.folders.iter().find(|(_, n)| n.path.ends_with(shoot)).expect("the folder").0;
    shown.order.ranks[&PhotoKey { folder: ix, row }]
}

/// THE COLLISION QUESTION OVER THE LIBRARY, ITS CANCEL AND ITS SKIP: a run over picks exported before finds both files
/// there: kind 8 is asked with the count over every destination folder and the words of the place chosen, told as the
/// Library's (its answers go to `library-export-answer`); Cancel (the dialog's own dispatcher) drops the run, writes
/// nothing and returns to the sheet; asked again, Skip existing runs and the line says what the person chose.
///
/// FALSIFIERS (run red): `confirm_dialog_core.rs`, `answer`: kind 8's Skip to the photo view's callback always (the run
/// never goes on: `redF`); `library_export_words.rs`, `collide_title`: "./export" (`redG`).
#[test]
fn a_second_run_asks_the_collision_question_with_the_library_s_numbers_and_its_answers_reach_the_library() {
    let (rig, win) = picked(&["a", "b"], 2, &[("a", 0), ("b", 0)]);
    rig.app.set_lib_export_dest(1);
    rig.exported(&[("a", 0), ("b", 0), ("b", 1)]);
    let (aw, w2) = (rig.app.as_weak(), Rc::new(Cell::new(-1)));
    // The window's callback as `library_export::wire` sets it, over the row's own pieces.
    let answered = w2.clone();
    rig.app.on_library_export_answer(move |code| answered.set(code));
    win.with(&rig, le::go);
    win.until(&rig, "the collision question", |_| rig.app.get_confirm_kind() == 8);
    let spec = crate::test_rig::confirm_state().published().clone();
    assert_eq!(spec.count, 2);
    assert_eq!(spec.title.as_str(), "of 2 files this export would write already exist in the export folders of the photos' own folders");
    // Cancel, through the dispatcher.
    crate::confirm_dialog::answer(&rig.app, &crate::test_rig::confirm_state(), crate::confirm_dialog::Via::Escape);
    assert_eq!(w2.get(), 0, "the Library's Cancel");
    assert!(rig.app.get_export_open(), "back to the sheet");
    win.with(&rig, |w| le::answered(w, w2.get()));
    assert_eq!(win.state.stage_name(), "idle");
    rig.app.set_export_open(false);
    // Asked again: Skip existing.
    win.with(&rig, le::go);
    win.until(&rig, "the question again", |_| rig.app.get_confirm_kind() == 8);
    let skip = spec.buttons.iter().position(|b| b.text.as_str() == "Skip existing").unwrap();
    crate::confirm_dialog::answer(&rig.app, &crate::test_rig::confirm_state(), crate::confirm_dialog::Via::Button(skip));
    assert_eq!(w2.get(), 1, "the Library's Skip existing");
    win.with(&rig, |w| le::answered(w, w2.get()));
    win.until(&rig, "the result", |w| w.line().is_some());
    assert_eq!(win.line().unwrap(), "Exported 0 picks into the export folders of 2 folders, 2 skipped (your choice)");
    let _ = aw;
}

/// "SHOW" OPENS THE FIRST FOLDER'S EXPORT FOLDER (the owner, 27 November 2026: "first folder's"), also when that
/// folder received nothing new: a person exports the picks of a and b into each folder's own export folder, a's pick
/// is already there and is skipped, b's is written; the notice names b (the one folder that received files) and its
/// "Show" opens a's export folder, the first folder's.
///
/// FALSIFIER (run red): `library_export.rs`, `finished`: "Show" from the first folder that received files ("Show: the
/// first folder's").
#[test]
fn show_opens_the_first_folder_s_export_folder_when_it_received_nothing_new() {
    let (rig, win) = picked(&["a", "b"], 2, &[("a", 0), ("b", 0)]);
    rig.app.set_lib_export_dest(1);
    rig.exported(&[("a", 0)]);
    let answered = Rc::new(Cell::new(-1));
    let a2 = answered.clone();
    rig.app.on_library_export_answer(move |code| a2.set(code));
    win.with(&rig, le::go);
    win.until(&rig, "the collision question", |_| rig.app.get_confirm_kind() == 8);
    let spec = crate::test_rig::confirm_state().published().clone();
    let skip = spec.buttons.iter().position(|b| b.text.as_str() == "Skip existing").unwrap();
    crate::confirm_dialog::answer(&rig.app, &crate::test_rig::confirm_state(), crate::confirm_dialog::Via::Button(skip));
    win.with(&rig, |w| le::answered(w, answered.get()));
    win.until(&rig, "the result", |w| w.line().is_some());
    assert!(rig.export_dir("b").join("p000000.jpg").is_file(), "b's pick written");
    assert!(win.line().unwrap().starts_with("Exported 1 pick into the export folder of b"), "{:?}", win.line());
    assert_eq!(win.origin().unwrap(), rig.tree.root.join("a").display().to_string(), "Show: the first folder's");
}

/// A RAW-only photo (`pNNNNNN.dng`): under the sheet's RAW choice Skip, the engine skips it before an export folder is
/// made.
fn raw_only(path: &Path, i: usize) -> Shot {
    Shot { has_raw: true, has_jpg: false, raw: Some(path.join(format!("p{i:06}.dng"))), jpg: None, ..Real::jpeg(path, i) }
}

/// NO "SHOW" AFTER AN EXPORT THAT WROTE NOTHING AND MADE NO EXPORT FOLDER (the owner's list of 6 December 2026, line 6:
/// "when every file you chose was skipped, so that no export folder was made, 'Show' still offers a folder that does not
/// exist"): a first export of RAW-only picks under Skip, into the one export folder and into each folder's own; every
/// photo is skipped, no export folder is made, and the result names no folder for "Show" (an empty origin: the notice
/// has no "Show"). Before: the top folder, and the first folder.
///
/// FALSIFIER (run red): `operation_notices.rs`, `export_show_origin`: `first` whatever `first_there` says (the old
/// fallback): "no Show".
#[test]
fn no_show_after_an_export_that_wrote_nothing_and_made_no_export_folder() {
    for dest in [0, 1] {
        let tree = Real::with(&["a", "b"], 2, raw_only);
        for shoot in ["a", "b"] {
            for i in 0..2 {
                fs::write(tree.root.join(shoot).join(format!("p{i:06}.dng")), b"generated RAW").unwrap();
            }
        }
        let (rig, win) = picked_over(Rig::over(tree), &[("a", 0), ("b", 1)]);
        rig.app.set_lib_export_dest(dest);
        win.with(&rig, le::go);
        win.until(&rig, "the result", |w| w.line().is_some());
        assert!(
            !rig.export_dir("a").exists() && !rig.export_dir("b").exists() && !rig.tree.root.join("export").exists(),
            "no export folder made (place {dest})"
        );
        assert!(win.line().unwrap().starts_with("Exported 0 picks"), "{:?}", win.line());
        assert_eq!(win.origin().as_deref(), Some(""), "no Show (place {dest})");
    }
}

/// THE LIST CHANGED UNDER THE QUESTION: with kind 8 open, the roll's listing changes (the Timeline: a new listing);
/// the answer's cloud count is refused by the engine as changed, and the run counts again over the new list and asks
/// again, with the same numbers.
///
/// FALSIFIER (run red, `redH`): `library_export.rs`, `refused`: the `ListChanged` arm drops the run.
#[test]
fn a_list_that_changed_under_the_question_is_counted_again_and_asked_again() {
    let (rig, win) = picked(&["a", "b"], 2, &[("a", 0), ("b", 1)]);
    rig.app.set_lib_export_dest(1);
    rig.exported(&[("a", 0), ("b", 0), ("b", 1)]);
    win.with(&rig, le::go);
    win.until(&rig, "the question", |_| rig.app.get_confirm_kind() == 8);
    // The roll goes to the Timeline (dates first, as the rotation rows do it): a new listing.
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
    rig.app.set_confirm_kind(0);
    win.with(&rig, |w| le::answered(w, 2));
    win.until(&rig, "asked again over the new list", |_| rig.app.get_confirm_kind() == 8);
    assert_eq!(crate::test_rig::confirm_state().published().count, 2);
}

/// CANCEL DURING THE RUN: the progress card's Cancel (the installed progress's flag, as `cancel-export` sets it) stops
/// the engine after the photo in flight; the line is the photo view's "Export cancelled" with what was written.
///
/// FALSIFIER (run red, `redI`): `library_export.rs`, `finished`: the stopped arm dropped (a "done" head for a stopped
/// run).
#[test]
fn cancel_during_the_run_stops_it_and_says_what_was_written() {
    let rig = Rig::new(&["a", "b"], 12);
    rig.real_photos(1600, 1200);
    let all: Vec<(&str, u32)> = ["a", "b"].iter().flat_map(|s| (0..12).map(move |r| (*s, r))).collect();
    rig.mark(&all, "p");
    rig.app.set_sel_open(true);
    rig.app.set_filter_mode(1);
    let mut win = Win::new();
    win.long = 1500;
    win.until(&rig, "the count", |_| rig.app.get_lib_count_out_col1() == 24);
    rig.app.set_lib_export_dest(1);
    win.with(&rig, le::go);
    win.until(&rig, "a photo written", |w| w.progress.done.load(Ordering::Relaxed) >= 1 || w.line().is_some());
    win.progress.cancel.store(true, Ordering::Relaxed);
    win.until(&rig, "the result", |w| w.line().is_some());
    let line = win.line().unwrap();
    assert!(line.starts_with("Export cancelled — ") && line.contains(" written before stopping"), "{line}");
}

/// THE RUN INTO THE ONE EXPORT FOLDER (the first choice): the sentence names the top folder; the files of both shoots go
/// into `<top folder>/export`, the second photo of the same name renamed by the engine's rule (` (<its folder>)`,
/// Codex handoff 78); the line names the top folder and "Show" opens the top folder's export folder.
///
/// FALSIFIER (run red, `redJ`): `library_export.rs`, `go`: `ExportDestination::EachFolder` whatever the switch says.
#[test]
fn a_run_into_the_one_export_folder_writes_there_with_the_name_rule_and_shows_it() {
    let (rig, win) = picked(&["a", "b"], 2, &[("a", 0), ("b", 0)]);
    assert_eq!(rig.app.get_lib_export_dest(), 0, "the first choice is the one export folder");
    let top = le::folder_name(&rig.tree.root);
    assert_eq!(rig.app.get_lib_out_sentence_one().as_str(), format!("picks → export copies → one export folder in {top}"));
    win.with(&rig, le::go);
    win.until(&rig, "the result", |w| w.line().is_some());
    let one = rig.tree.root.join("export");
    assert!(one.join("p000000.jpg").is_file() && one.join("p000000 (b).jpg").is_file(), "the name rule in the one folder");
    assert!(!rig.export_dir("a").exists() && !rig.export_dir("b").exists(), "nothing in the shoots' own export folders");
    assert_eq!(win.line().unwrap(), format!("Exported 2 picks into one export folder in {top}"));
    assert_eq!(win.origin().unwrap(), rig.tree.root.display().to_string(), "Show: the top folder's export folder");
}

/// THE CLOUD QUESTION OVER THE LIBRARY, END TO END (through the engine's row door, `prepare_export_with_cloud`, with
/// one picked photo's file counted as only in the cloud): kind 9 is asked with the count, told as the Library's; the
/// person declines (Cancel): nothing is exported or downloaded and the sheet comes back; asked again and agreed
/// ("Download and export"): the run reads that photo and both files are written.
///
/// FALSIFIER (run red, `redR`): `library_export.rs`, `answered`: `ExportCloud::Skip` for the agreement (the cloud photo
/// is skipped, not downloaded).
#[test]
fn the_cloud_question_declined_exports_nothing_and_agreed_downloads_and_exports() {
    fn a0_in_cloud(path: &Path) -> bool {
        path.file_name().is_some_and(|n| n == "p000000.jpg") && path.parent().is_some_and(|d| d.ends_with("a"))
    }
    fn prepare(s: crate::roll_model::FileSelection, r: crate::library_files::export::ExportRecipe,
        d: crate::library_files::export::ExportDestination) -> Result<crate::library_files::export::ExportPlan, crate::library_files::SubmitError> {
        crate::library_files::export::prepare_export_with_cloud(s, r, d, a0_in_cloud)
    }
    let (rig, mut win) = picked(&["a", "b"], 2, &[("a", 0), ("b", 0)]);
    win.prepare = prepare;
    rig.app.set_lib_export_dest(1);
    win.with(&rig, le::go);
    win.until(&rig, "the cloud question", |_| rig.app.get_confirm_kind() == 9);
    let spec = crate::test_rig::confirm_state().published().clone();
    assert_eq!(spec.count, 1, "one file would download");
    assert_eq!(spec.title.as_str(), "file only in the cloud → download, then export", "the Library's count is of files");
    assert_eq!(crate::test_rig::confirm_state().told().export_asker, crate::confirm_dialog::ExportAsked::Library);
    win.with(&rig, |w| le::answered(w, 3));
    assert_eq!(win.state.stage_name(), "idle");
    assert!(!rig.export_dir("a").exists() && !rig.export_dir("b").exists(), "declined: nothing exported");
    rig.app.set_confirm_kind(0);
    win.with(&rig, le::go);
    win.until(&rig, "the cloud question again", |_| rig.app.get_confirm_kind() == 9);
    rig.app.set_confirm_kind(0);
    win.with(&rig, |w| le::answered(w, 4));
    win.until(&rig, "the result", |w| w.line().is_some());
    assert!(rig.export_dir("a").join("p000000.jpg").is_file(), "agreed: the cloud photo downloaded and exported");
    assert!(rig.export_dir("b").join("p000000.jpg").is_file());
    assert_eq!(win.line().unwrap(), "Exported 2 picks into the export folders of 2 folders");
}

/// AN EXPORT FOLDER THAT CANNOT BE MADE: when shoot a's export folder cannot be made (a file stands in its place after
/// the count, as on a read-only card the folder would be refused), the engine refuses that folder before decoding and the
/// other folder still exports; the line says which folder's export folder could not be made and the system's reason.
///
/// FALSIFIER (run red, `redT`): `library_export.rs`, `finished`: the `not_made` clause left out.
#[test]
fn an_export_folder_that_cannot_be_made_is_named_with_its_reason() {
    // The count looks at a's photo first; the worker's own look at it, just before the folder is made, puts a file
    // where the folder would go (as the engine's row does).
    fn block_a(path: &Path) -> bool {
        static LOOKS: AtomicUsize = AtomicUsize::new(0);
        if path.parent().is_some_and(|d| d.ends_with("a")) && path.file_name().is_some_and(|n| n == "p000000.jpg")
            && LOOKS.fetch_add(1, Ordering::SeqCst) >= 1 {
            let _ = fs::write(path.parent().unwrap().join("export"), b"generated blocker");
        }
        false
    }
    fn prepare(s: crate::roll_model::FileSelection, r: crate::library_files::export::ExportRecipe,
        d: crate::library_files::export::ExportDestination) -> Result<crate::library_files::export::ExportPlan, crate::library_files::SubmitError> {
        crate::library_files::export::prepare_export_with_cloud(s, r, d, block_a)
    }
    let (rig, mut win) = picked(&["a", "b"], 2, &[("a", 0), ("b", 0)]);
    win.prepare = prepare;
    rig.app.set_lib_export_dest(1);
    win.with(&rig, le::go);
    win.until(&rig, "the result", |w| w.line().is_some());
    let line = win.line().unwrap();
    assert!(rig.export_dir("b").join("p000000.jpg").is_file(), "the other folder exported");
    assert!(line.starts_with("Exported 1 pick into the export folder of b, 1 failed, the export folder of a could not be made: "), "{line}");
}

/// THE PREVIEW SAMPLE OVER THE LIBRARY: the first photo of the Library's set (in the Library's order), not the photo
/// view's.
///
/// FALSIFIER (run red, `redK`): `library_export.rs`, `sample_shot`: the outlined photo first.
#[test]
fn the_sheet_samples_the_first_photo_of_the_library_s_set() {
    let (rig, _win) = picked(&["a", "b"], 3, &[("b", 2), ("a", 1)]);
    rig.outline(rig.rank_of("b", 0));
    let shot = le::sample_shot(&rig.view.borrow(), 1, false).expect("a sample");
    assert_eq!(shot.jpg.as_deref(), Some(rig.tree.root.join("a").join("p000001.jpg").as_path()));
}

// ── The sheet's markup ─────────────────────────────────────────────────────────────────────────────────────────────

/// The export sheet open in list mode with two presets, over the Library (`library`) or the photo view.
fn sheet(app: &ui::MainWindow, over_library: bool, split: bool) {
    app.set_wm_preset_names(slint::ModelRc::new(slint::VecModel::from(vec![
        slint::SharedString::from("Web"), slint::SharedString::from("Full size"),
    ])));
    library(app, over_library);
    app.set_lib_export_split(split);
    app.set_export_mode(0);
    app.set_export_open(true);
    flush();
}

/// THE SWITCH UNDER THE TITLE, ITS EDGES ON THE CARDS' EDGES, ITS LABEL IN THE CAPTION STYLE, AT 100 % AND 150 %: over
/// the Library with two places it stands under the title line and above the description, its left and right edges
/// exactly the preset cards' and the runs card's (the owner: "the length of the switch does not align with the rest of
/// the content"); its label is "EXPORT TO" in capitals, as tall as "CHOOSE A PRESET" (one style).
///
/// FALSIFIER (run red, `redL`): `main_window.slint`, the switch row given the header's 36 px shortfall on its right (its width the
/// title's, short of the cards' right edge).
#[test]
fn the_switch_stands_under_the_title_with_the_cards_edges_at_100_and_150_percent() {
    for scale in [1.0f32, 1.5] {
        let app = crate::test_rig::boot_photo_scaled(1200.0, 800.0, scale);
        sheet(&app, true, true);
        let seg = rect_of(&app, "MainWindow::expdestseg").expect("the switch over the Library with two places");
        let runs = rect_of(&app, "MainWindow::exruns").expect("the runs card");
        let card = rect(&E::find_by_element_id(&app, "MainWindow::pcard").next().expect("a preset card"));
        assert_eq!((seg.0, seg.0 + seg.2), (runs.0, runs.0 + runs.2), "{scale}: the switch's edges are the runs card's");
        assert_eq!((seg.0, seg.0 + seg.2), (card.0, card.0 + card.2), "{scale}: and the preset cards'");
        let title = rect_of(&app, "MainWindow::expsent").unwrap();
        let lab = E::find_by_element_id(&app, "MainWindow::expdestlab").next().expect("the label");
        assert!(rect(&lab).1 >= title.1 + title.3 && seg.1 > rect(&lab).1, "{scale}: under the title line, label above");
        assert!(seg.1 + seg.3 <= runs.1, "{scale}: above the body");
        assert_eq!(lab.accessible_label().unwrap().as_str(), "EXPORT TO");
        let preset = E::find_by_accessible_label(&app, "CHOOSE A PRESET").next().expect("the caption");
        assert_eq!(rect(&lab).3, rect(&preset).3, "{scale}: the caption's style");
    }
}

/// WHERE THE SWITCH IS NOT, AND WHERE IT IS: never in the photo view (whatever the Library published); over the Library
/// at every export, also when the two places are one (DECISIONS LB21, LQ9: "ask each time").
///
/// FALSIFIERS (run red): `main_window.slint`, the switch's gate without `root.rv-lib` (`redM`); the gate with
/// `root.lib-export-split` again (the drift fix's red: "one place: the switch is asked too").
#[test]
fn the_switch_is_never_in_the_photo_view_and_is_asked_each_time_over_the_library() {
    let app = crate::test_rig::boot_folder(1200.0, 800.0);
    sheet(&app, false, true);
    assert!(rect_of(&app, "MainWindow::expdest").is_none(), "the photo view: no switch");
    app.set_export_open(false);
    flush();
    sheet(&app, true, false);
    assert!(rect_of(&app, "MainWindow::expdest").is_some(), "one place: the switch is asked too");
}

/// THE SENTENCE FOLLOWS THE CHOICE AT ONCE; THE CHOICE IS KEPT UNTIL FALCON CLOSES: a press on the second segment
/// shows the each-folder sentence and description in the same frame; closed and opened again, the sheet keeps it; a
/// new window (a new start of Falcon) begins with the one export folder.
///
/// FALSIFIER (run red, `redN`): `main_window.slint`, `changed export-open` resets `lib-export-dest` to 0.
#[test]
fn the_choice_changes_the_words_at_once_and_is_kept_across_openings_but_not_starts() {
    let app = crate::test_rig::boot_folder(1200.0, 800.0);
    app.set_lib_out_sentence_one("picks → one".into());
    app.set_lib_out_sentence_each("picks → each".into());
    app.set_lib_out_description_one("into one".into());
    app.set_lib_out_description_each("into each".into());
    app.set_lib_count_out_col1(38);
    sheet(&app, true, true);
    let sentence = || E::find_by_element_id(&app, "MainWindow::expsent").next().unwrap().accessible_label().unwrap().to_string();
    assert_eq!((app.get_lib_export_dest(), sentence()), (0, "picks → one".to_string()));
    let seg = rect_of(&app, "MainWindow::expdestseg").unwrap();
    click(&app, seg.0 + seg.2 * 0.75, seg.1 + seg.3 / 2.0);
    assert_eq!((app.get_lib_export_dest(), sentence()), (1, "picks → each".to_string()), "the second segment");
    assert!(E::find_by_accessible_label(&app, "into each").next().is_some(), "the description too");
    for _ in 0..2 {
        app.set_export_open(false);
        flush();
        app.set_export_open(true);
        flush();
        assert_eq!(app.get_lib_export_dest(), 1, "kept across openings");
    }
    let fresh = crate::test_rig::boot(1200.0, 800.0);
    assert_eq!(fresh.get_lib_export_dest(), 0, "each start: the one export folder");
}

/// THE PHOTO VIEW'S SHEET IS ITS OWN: with the Library's facts published and the Library not shown, the sheet's count,
/// sentence and description are the photo view's, and its Export calls the photo view's run.
///
/// FALSIFIER (run red, `redO`): `main_window.slint`, `exp-count` reads `lib-count-out-col1` in both views.
#[test]
fn the_photo_view_s_sheet_reads_only_the_photo_view_s_facts() {
    let app = crate::test_rig::boot_folder(1200.0, 800.0);
    app.set_count_out_col1(7);
    app.set_out_web_sentence("photo view sentence".into());
    app.set_lib_count_out_col1(38);
    app.set_lib_out_sentence_one("library sentence".into());
    app.set_lib_out_sentence_each("library sentence".into());
    sheet(&app, false, true);
    assert_eq!(E::find_by_element_id(&app, "MainWindow::expsent").next().unwrap().accessible_label().unwrap().as_str(), "photo view sentence");
    assert!(E::find_by_accessible_label(&app, "7").next().is_some(), "the photo view's count");
    let calls = Rc::new(RefCell::new(Vec::new()));
    let (c1, c2) = (calls.clone(), calls.clone());
    app.on_export_web(move || c1.borrow_mut().push("photo view"));
    app.on_library_export_go(move || c2.borrow_mut().push("library"));
    app.set_sel_preset(0);
    flush();
    // The sheet's Export: the right one of its two buttons.
    let row = rect_of(&app, "MainWindow::exactrow").expect("the sheet's buttons");
    click(&app, row.0 + row.2 * 0.75, mid(row).1);
    assert_eq!(calls.borrow().as_slice(), ["photo view"]);
}

/// THE DISPATCHER ANSWERS THE ASKER OF THE EXPORT'S QUESTIONS: told by the photo view, kind 8's and kind 9's answers
/// call the photo view's callbacks as before; told by the Library, the Library's answer with its number (the cloud
/// question's Cancel 3 and Download and export 4 too, which the Library's rows cannot reach with a real cloud-only file).
///
/// FALSIFIER (run red, `redP`): `confirm_dialog_core.rs`, `tell_collide` keeps `ExportAsked::Library` (the photo view's
/// answer goes to the Library).
#[test]
fn the_export_questions_answer_their_asker() {
    use crate::confirm_dialog::{ask, answer, ConfirmKind as K, Via};
    let app = crate::test_rig::boot(1200.0, 800.0);
    let state = crate::test_rig::confirm_state();
    let calls = Rc::new(RefCell::new(Vec::<String>::new()));
    for (name, set) in [("skip", 0), ("overwrite", 1), ("cloud go", 2), ("cloud cancel", 3), ("collide cancel", 4)] {
        let c = calls.clone();
        let push = move || c.borrow_mut().push(name.to_string());
        match set {
            0 => app.on_export_collide_skip(push),
            1 => app.on_export_collide_overwrite(push),
            2 => app.on_export_cloud_go(push),
            3 => app.on_export_cloud_cancel(push),
            _ => app.on_export_collide_cancel(push),
        }
    }
    let c = calls.clone();
    app.on_library_export_answer(move |n| c.borrow_mut().push(format!("library {n}")));
    let press = |kind: K, label: &str| {
        ask(&app, &state, kind);
        let i = state.published().buttons.iter().position(|b| b.text.as_str() == label).unwrap();
        answer(&app, &state, Via::Button(i));
    };
    // The Library asks first, then the photo view: each question goes back to whoever asked it last.
    state.tell_library_collide(1, "t");
    press(K::ExportCollide, "Skip existing");
    state.tell_library_collide(1, "t");
    press(K::ExportCollide, "Overwrite");
    state.tell_library_collide(1, "t");
    press(K::ExportCollide, "Cancel");
    state.tell_library_cloud(1);
    press(K::ExportCloud, "Download and export");
    state.tell_library_cloud(1);
    press(K::ExportCloud, "Cancel");
    state.tell_collide(1, "t");
    press(K::ExportCollide, "Skip existing");
    state.tell_library_cloud(1);
    state.tell_cloud(1);
    press(K::ExportCloud, "Download and export");
    assert_eq!(calls.borrow().as_slice(), ["library 1", "library 2", "library 0", "library 4", "library 3", "skip", "cloud go"]);
}

/// THE FRESH WALK'S LENGTH ON A 100000-PHOTO GENERATED ROLL (a measurement the main session asked for, ANSWER-LIBEXPORT
/// point 2; not a gate, so it runs only when asked: `cargo test -- --ignored fresh_walk_time`): 100 folders of 1000
/// photos listed by the rig's in-memory lister (no disk, no picture service), the time from `walk_again` to the new
/// walk's finished snapshot, and to the anchor photo standing at its place again. What a person would see during it:
/// the roll filling in again from its first folders.
#[test]
#[ignore = "a measurement, run on request"]
fn fresh_walk_time_on_a_100000_photo_roll() {
    let names: Vec<String> = (0..100).map(|i| format!("s{i:03}")).collect();
    let shoots: Vec<&str> = names.iter().map(String::as_str).collect();
    let start = Instant::now();
    let rig = Rig::new(&shoots, 1000);
    let first = start.elapsed();
    rig.app.invoke_roll_seek(0.5);
    rig.frames(3);
    let before = rig.view.borrow().pos(&rig.app);
    let t = Instant::now();
    rig.view.borrow_mut().walk_again(&rig.app);
    let mut placed = None;
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        rig.frame();
        let pos = rig.view.borrow().pos(&rig.app);
        if placed.is_none() && (pos - before).abs() < 0.5 { placed = Some(t.elapsed()); }
        if rig.view.borrow_mut().snapshot().is_some_and(|s| s.order.photos.len() == 100_000 && s.progress == Progress::Finished) { break; }
        assert!(Instant::now() < end, "never: the fresh walk");
    }
    let finished = t.elapsed();
    println!("FRESH-WALK-TIME first walk {first:?}; fresh walk to finished {finished:?}; place back after {placed:?} (roll pos {before:.0})");
}

/// THE REVIEW PANEL'S SELECTED TAB STAYS THROUGH THE FRESH WALK: exporting the selection from the Selected tab, the
/// restart empties the choice until its walk has finished; the tab does not leave for another meanwhile, and the choice
/// is chosen again.
///
/// FALSIFIER (run red, `redQ`): `roll_review.rs`, the Selected tab's exit without `!s.choice_pending()`.
#[test]
fn the_selected_tab_and_its_choice_stay_through_the_fresh_walk() {
    let rig = disk_rig(&["a", "b"], 3, &["a", "b"]);
    {
        let mut view = rig.view.borrow_mut();
        let s = view.session.as_mut().unwrap();
        let shown = s.shown.clone().unwrap();
        s.choice.sync(&shown);
        for (shoot, row) in [("a", 1), ("b", 2)] {
            s.choice.toggle(&shown, shown.order.photos[rig_rank(&shown, shoot, row)]);
        }
    }
    rig.app.set_sel_open(true);
    rig.app.set_filter_mode(5);
    // The panel's tab change, as the app wires it (the Selected tab's exit asks for another tab through it).
    let aw = rig.app.as_weak();
    rig.app.on_set_filter(move |tab| if let Some(a) = aw.upgrade() { a.set_filter_mode(tab) });
    let win = Win::new();
    win.until(&rig, "the selection's count", |_| rig.app.get_lib_count_out_col1() == 2);
    rig.app.set_lib_export_dest(1);
    let sessions = rig.view.borrow().cancelled;
    win.with(&rig, le::go);
    win.until(&rig, "the result", |w| w.line().is_some());
    assert_eq!(rig.view.borrow().cancelled, sessions + 1, "a fresh walk");
    for _ in 0..30 {
        rig.frame();
        assert_eq!(rig.app.get_filter_mode(), 5, "the Selected tab stays while the choice is to come back");
    }
    rig.until(10);
    rig.frames(2);
    assert_eq!(rig.app.get_filter_mode(), 5);
    assert_eq!(rig.view.borrow().session.as_ref().unwrap().choice.len(), 2, "the choice is back");
    // A walk slower than the rig's (a real disk): the choice is let go until the walk ends; the tab stays meanwhile.
    rig.view.borrow_mut().session.as_mut().unwrap().hold_choice_for_rows();
    for _ in 0..10 {
        rig.frame();
        assert_eq!(rig.app.get_filter_mode(), 5, "the Selected tab stays while the choice is to come back");
    }
}

/// ONE MEASURED FRESH WALK ON A GENERATED ON-DISK TREE (the main session's request: one run, not a campaign; runs only
/// when asked: `cargo test -- --ignored fresh_walk_on_disk`): 30 folders of 100 real JPEG files, walked from the disk by
/// the app's own lister (no date cache, no picture service: the rows have no GPU), the time from `walk_again` to the
/// fresh walk's finished snapshot and to the roll standing at its place again.
#[test]
#[ignore = "a measurement, run on request"]
fn fresh_walk_on_disk_of_3000_photos() {
    let names: Vec<String> = (0..30).map(|i| format!("s{i:02}")).collect();
    let shoots: Vec<&str> = names.iter().map(String::as_str).collect();
    let tree = Real::new(&shoots, 100);
    let bytes = jpeg(64, 48);
    for s in &shoots {
        for i in 0..100 { fs::write(tree.root.join(s).join(format!("p{i:06}.jpg")), &bytes).unwrap(); }
    }
    let app = crate::test_rig::boot(1280.0, 800.0);
    let view: View = Rc::new(RefCell::new(RollView::with(&app, Box::new(|root, w, s| {
        RollModel::start(Arc::new(falcon_decode::walk::DiskLister), root, app_walk_config(), w, s)
    }), None)));
    library(&app, true);
    let frame = || { view.borrow_mut().frame(&app, Some(tree.root.as_path())); flush(); };
    let finished = |n: usize| view.borrow_mut().snapshot().is_some_and(|s| s.order.photos.len() == n && s.progress == Progress::Finished);
    let t = Instant::now();
    while !finished(3000) { frame(); assert!(t.elapsed() < Duration::from_secs(120), "never: the first walk"); }
    let first = t.elapsed();
    frame();
    app.invoke_roll_seek(0.5);
    for _ in 0..3 { frame(); }
    let before = view.borrow().pos(&app);
    let t = Instant::now();
    view.borrow_mut().walk_again(&app);
    let mut placed = None;
    loop {
        frame();
        if placed.is_none() && (view.borrow().pos(&app) - before).abs() < 0.5 { placed = Some(t.elapsed()); }
        if finished(3000) && placed.is_some() { break; }
        assert!(t.elapsed() < Duration::from_secs(120), "never: the fresh walk");
    }
    println!("FRESH-WALK-DISK first walk {first:?}; fresh walk to finished and placed {:?}; place back after {placed:?}", t.elapsed());
}

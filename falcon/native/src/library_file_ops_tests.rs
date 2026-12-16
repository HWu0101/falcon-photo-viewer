//! The Library's file actions on screen (`library_file_ops.rs`, `library_file_words.rs`, the confirm dialog's
//! per-folder list; the brief LIBFILES, 27 November 2026). A child module of `library_export_tests.rs` (its real disk
//! walk over generated JPEG files in the temp folder, and the marks' rig above it), so the runs copy, move and delete
//! real generated files through the real engine (`library_files`). The Recycle Bin is a STAND-IN: a folder beside the
//! generated tree (`library_files::install_with_bin_folder`), so no row sends anything to the real bin or deletes a
//! file for good. The Library's side is driven on a [`Win`]: the window's pieces `library_file_ops::with_window` hands
//! it in the app, here a row's own. Each row names the edits that make it fail (each seen red).
use super::*;
use crate::{
    confirm_dialog::{self, ConfirmKind, LibraryFiles},
    library_file_ops as lf,
    tick::NotifEntry,
};

#[path = "library_file_ops_back_tests.rs"]
mod back_rows; // the brief LIBFIX: Undo and Recover never lost (its rows use this file's `Win` and real disk walk)

const SEP: char = std::path::MAIN_SEPARATOR;

/// A row's own window pieces for the Library's file actions (`library_file_ops::Window`): the confirm dialog of the
/// booted window, the roll, the Library's file actions over the row's own busy flag and a stand-in bin, and recorders.
struct Win {
    state: lf::State,
    said: RefCell<Vec<String>>,
    notices: RefCell<Vec<NotifEntry>>,
    retired: RefCell<Vec<u64>>,
    busy: Arc<AtomicBool>,
    actions: Rc<FileActions>,
    bin: PathBuf,
}
impl Win {
    fn new(rig: &Rig) -> Self {
        let busy = Arc::new(AtomicBool::new(false));
        let bin = rig.tree.root.with_extension("bin");
        fs::create_dir_all(&bin).unwrap();
        let actions = crate::library_files::install_with_bin_folder(busy.clone(), rig.tree.root.clone(), bin.clone());
        Self { state: lf::State::default(), said: RefCell::default(), notices: RefCell::default(), retired: RefCell::default(), busy, actions, bin }
    }
    fn with<R>(&self, rig: &Rig, act: impl FnOnce(&lf::Window<'_>) -> R) -> R {
        let say = |text: &str| self.said.borrow_mut().push(text.to_owned());
        let reject = |marks: &crate::roll_model::MarkSelection| crate::roll_view::mark_rejected(&rig.app, &rig.view, marks, &self.notices);
        let retire = |seqs: &[u64]| self.retired.borrow_mut().extend_from_slice(seqs);
        let confirm = crate::test_rig::confirm_state();
        act(&lf::Window {
            app: &rig.app, state: &self.state, confirm: &confirm, roll: &rig.view, actions: Some(self.actions.clone()),
            notices: &self.notices, say: &say, reject: &reject, retire: &retire,
        })
    }
    /// The tick (the roll's frame, then this file's step; the busy flag re-read as the app's notices step does) until
    /// `done`, at most 30 seconds.
    fn until(&self, rig: &Rig, what: &str, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            rig.frame();
            self.with(rig, lf::step);
            rig.app.set_sel_busy(self.busy.load(Ordering::SeqCst));
            flush();
            if done(self) { return; }
            assert!(
                Instant::now() < end,
                "never: {what} (the question stands at {}; said: {:?})",
                self.state.stage_name(),
                self.said.borrow().as_slice(),
            );
            std::thread::yield_now();
        }
    }
    /// Until the roll's walk has ended, its shown list is current, and no file operation runs.
    fn settled(&self, rig: &Rig) {
        self.until_settled(rig, "the roll's walk ended, its list is current and nothing is running", |_| true);
    }
    /// Also wait for the previous action's expected changes to reach the shown list.
    fn until_settled(&self, rig: &Rig, what: &str, ready: impl Fn(&RollSnapshot) -> bool) {
        self.until(rig, what, |w| {
            if w.busy.load(Ordering::SeqCst) || w.state.walk_wanted().is_some() { return false; }
            let Some(scope) = rig.view.borrow().file_scope() else { return false; };
            let (shown, publication) = scope.into_parts();
            shown.progress == Progress::Finished && ready(&shown) && publication.is_current()
        });
    }
    fn texts(&self) -> Vec<String> {
        self.notices.borrow().iter().map(|n| n.text.clone()).collect()
    }
    fn answer(&self, rig: &Rig, code: i32) {
        self.with(rig, |w| lf::answered(w, code));
    }
    /// What the dialog shows now (the spec the window holds).
    fn spec(&self) -> confirm_dialog::ConfirmSpec {
        crate::test_rig::confirm_state().published().clone()
    }
    fn list(&self) -> Vec<String> {
        self.spec().list.iter().map(|l| l.to_string()).collect()
    }
    fn buttons(&self) -> Vec<String> {
        self.spec().buttons.iter().map(|b| b.text.to_string()).collect()
    }
}
impl Drop for Win {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.bin);
    }
}

/// The Library over real generated folders (a real disk walk), the Review panel open on Picks.
fn library_of(shoots: &[&str], per: usize) -> Rig {
    let rig = disk_rig(shoots, per, &[]);
    rig.app.set_sel_open(true);
    rig.app.set_filter_mode(1);
    rig
}

fn photo(rig: &Rig, shoot: &str, row: u32) -> PathBuf {
    rig.tree.root.join(shoot).join(format!("p{row:06}.jpg"))
}

/// Files in a folder's Rejected folder, as an earlier Move left them.
fn rejected_files(rig: &Rig, shoot: &str, n: usize) {
    let dir = rig.tree.root.join(shoot).join("Rejected");
    fs::create_dir_all(&dir).unwrap();
    for i in 0..n {
        fs::write(dir.join(format!("old{i}.jpg")), jpeg(8, 8)).unwrap();
    }
}

/// Chooses these photos in the roll (the Ctrl-click toggle's own entry).
fn choose(rig: &Rig, photos: &[(&str, u32)]) {
    {
        let mut view = rig.view.borrow_mut();
        let s = view.session.as_mut().unwrap();
        let shown = s.shown.clone().unwrap();
        s.choice.sync(&shown);
        for &(shoot, row) in photos {
            s.choice.toggle(&shown, shown.order.photos[rig_rank(&shown, shoot, row)]);
        }
    }
    rig.frames(2);
}

/// THE THREE BUTTONS ARE ON OVER THE LIBRARY AND COUNT THE LIBRARY: Copy counts the panel's list (the export's count),
/// Move every rejected photo the Library shows, Empty the files in the Rejected folders of the Library's folders; the
/// photo view's own counts stay their own (0 here).
///
/// FALSIFIERS (run red): `library_file_ops.rs`, `count_bin`: the number of Rejected folders in place of their files
/// (`redA`: 2 for 3); `main_window.slint`: `review-lib-move: false` (`redB`).
#[test]
fn the_three_buttons_are_on_over_the_library_and_count_the_library() {
    let rig = library_of(&["a", "b"], 3);
    rig.mark(&[("a", 0), ("b", 1)], "p");
    rig.mark(&[("a", 1), ("a", 2), ("b", 2)], "x");
    rejected_files(&rig, "a", 2);
    rejected_files(&rig, "b", 1);
    let win = Win::new(&rig);
    assert!(rig.app.get_review_lib_copy() && rig.app.get_review_lib_move() && rig.app.get_review_lib_empty(), "the three buttons are on");
    win.until(&rig, "the Library's rejects and the files in its Rejected folders", |_| {
        rig.app.get_lib_count_rejects() == 3 && rig.app.get_lib_count_bin() == 3
    });
    assert_eq!((rig.app.get_count_rejects(), rig.app.get_count_bin()), (0, 0), "the photo view's own counts stay its own");
    assert_eq!(rig.app.get_lib_copy_dest(), 1, "each start: a Picks folder in each folder");
}

/// MOVE REJECTED OVER SEVERAL FOLDERS, END TO END: the dialog says the picked words with one line a folder, the run
/// moves each photo into the Rejected folder of its own folder, the notice says so and offers Undo, one fresh walk is
/// asked, and Undo brings every folder's files back.
///
/// FALSIFIERS (run red): `library_file_ops.rs`, `move_words`: the list for one folder too (`rows.len() >= 1`, `redC`, the
/// next row); `library_file_words.rs`, `folder_line`: the Rejected part dropped (`redD`); `library_file_ops.rs`,
/// `file_result`: the stamp not kept on the notice (`redE`); `changed`: no walk asked (`redF`).
#[test]
fn move_rejected_over_two_folders_says_the_picked_words_moves_each_to_its_own_rejected_and_undo_brings_all_back() {
    let rig = library_of(&["a", "b", "c"], 3);
    rig.mark(&[("a", 0), ("a", 1), ("b", 2)], "x");
    let win = Win::new(&rig);
    win.until(&rig, "the rejects counted", |_| rig.app.get_lib_count_rejects() == 3);
    win.with(&rig, |w| lf::ask(w, 2));
    assert_eq!(rig.app.get_confirm_kind(), 2, "Move's dialog");
    let spec = win.spec();
    assert!(spec.show_count);
    assert_eq!(spec.count, 3);
    assert_eq!(spec.title.as_str(), "rejects → move to ./Rejected, in 2 folders");
    assert_eq!(spec.body.as_str(), "Moves the RAW + image of each into the Rejected folder of its own folder — reversible with Undo.");
    assert_eq!(win.list(), [format!("2 · a{SEP}Rejected"), format!("1 · b{SEP}Rejected")]);
    assert_eq!(win.buttons(), ["Cancel", "Move rejects"]);
    let walks = WALKS_AGAIN.with(Cell::get);
    win.answer(&rig, 2);
    assert_eq!(rig.app.get_confirm_kind(), 0, "the dialog closes as the run starts");
    assert_eq!(win.said.borrow().as_slice(), ["Moving rejects…"]);
    win.until(&rig, "the move's notice", |w| !w.notices.borrow().is_empty());
    assert_eq!(win.texts(), ["Moved 3 file(s) → the Rejected folder of each photo's folder"]);
    let moved = |shoot: &str, row: u32| rig.tree.root.join(shoot).join("Rejected").join(format!("p{row:06}.jpg"));
    assert!(moved("a", 0).is_file() && moved("a", 1).is_file() && moved("b", 2).is_file(), "each in its own folder's Rejected");
    assert!(!photo(&rig, "a", 0).exists() && !rig.tree.root.join("c").join("Rejected").exists());
    let seq = {
        let notices = win.notices.borrow();
        assert!(notices[0].undoable && !notices[0].recover, "the notice offers Undo");
        notices[0].seq.expect("the move's stamp")
    };
    win.settled(&rig);
    assert_eq!(WALKS_AGAIN.with(Cell::get), walks + 1, "one fresh walk shows the truth");
    assert!(lf::offers(seq) && lf::any_move(), "the Library can take the move back");
    assert!(lf::take_back(false, seq), "the notice's Undo is the Library's");
    assert!(!lf::take_back(false, seq + 1000), "another stamp is not");
    win.until(&rig, "the undo's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.texts()[1], "Undo move: 3 file(s) back in their folders");
    assert!(photo(&rig, "a", 0).is_file() && photo(&rig, "a", 1).is_file() && photo(&rig, "b", 2).is_file(), "every folder's files are back");
    win.settled(&rig);
    assert!(!lf::offers(seq), "taken back: no longer offered");
    assert_eq!(win.retired.borrow().as_slice(), [seq], "its notice stops offering Undo");
}

/// Fixture listings told to a bare dialog: what it would show.
fn shown_as(told: LibraryFiles, kind: ConfirmKind) -> confirm_dialog::ConfirmSpec {
    let app = boot(1280.0, 800.0);
    let state = crate::test_rig::confirm_state();
    state.tell_library_files(told);
    confirm_dialog::ask(&app, &state, kind);
    let spec = state.published().clone();
    spec
}

/// OVER ONE FOLDER THE LIBRARY SAYS THE PHOTO VIEW'S OWN WORDS: Move's built line and body with no list; Copy's built
/// line and body, and its "COPY TO" row all the same (Copy picks asks each time, DECISIONS LB21, LQ9: a person copying
/// picks that all lie in the top folder is asked too, and both choices name that folder's Picks folder). With the
/// photos below the top folder each place has its words; the folders are counted.
///
/// FALSIFIERS (run red): `library_file_ops.rs`, `move_words`: `rows.len() >= 1` (`redC`); `copy_words`: `split && one`
/// → `one` (the row's words without the row: `redG`); `copy_words`: `places: split` (the drift fix's red: "asked each
/// time").
#[test]
fn over_one_folder_the_dialogs_say_the_photo_view_s_words_and_over_several_copy_names_each_place() {
    let all = |s: &RollSnapshot| (0..s.order.photos.len()).collect::<Vec<_>>();
    let top = fixture(3, &[]);
    let spec = shown_as(lf::move_words(&top, &all(&top)), ConfirmKind::MoveRejects);
    assert_eq!(spec.title.as_str(), "rejects → move to ./Rejected");
    assert_eq!(spec.body.as_str(), "Moves the RAW + image out of the folder — reversible (they go to ./Rejected, not the bin).");
    assert!(spec.list.is_empty() && spec.count == 3);
    let both = crate::support::CopyContent::Both;
    for one in [false, true] {
        let told = lf::copy_words(&top, &all(&top), 1, both, one);
        assert!(told.places, "every photo in the top folder: one place, and the row is asked each time");
        assert_eq!(told.title.as_str(), crate::support::out_confirm_title(1, 3));
        assert_eq!(told.body.as_str(), crate::support::out_confirm_body(1, 3, 0));
    }
    let many = fixture(1, &[2, 2, 1]);
    let each = lf::copy_words(&many, &all(&many), 1, both, false);
    assert!(each.places && each.count == 6);
    assert_eq!(each.title.as_str(), "picks from 4 folders → a Picks folder in each");
    assert_eq!(each.body.as_str(), "Each folder gets its own Picks folder with copies of its picks (the RAW + image of each). The originals stay.");
    let one = lf::copy_words(&many, &all(&many), 1, both, true);
    assert_eq!(one.title.as_str(), "picks from 4 folders → one Picks folder");
    assert_eq!(one.body.as_str(), "All copies go into one Picks folder in Trip 2026. The originals stay.");
    let spec = shown_as(each, ConfirmKind::CopyPicks);
    assert!(spec.places && spec.library && spec.show_count && spec.count == 6, "the row, the Library's rejects row, the count");
    // The list's lines name a folder by its path from the top folder, the top folder by its own name.
    let moved = lf::move_words(&many, &all(&many));
    let lines: Vec<String> = moved.list.iter().map(|l| l.to_string()).collect();
    assert_eq!(lines, [format!("1 · Trip 2026{SEP}Rejected"), format!("2 · Day1{SEP}Rejected"), format!("2 · Day2{SEP}Rejected"), format!("1 · Day3{SEP}Rejected")]);
    assert_eq!(moved.title.as_str(), "rejects → move to ./Rejected, in 4 folders");
}

/// THE ROW "COPY TO" UNDER THE "RAW + IMAGE" ROW (the owner, 22 November 2026, Q11 A: "one more row of two choices in
/// the sheet, under the 'RAW + image' row"): a person opening Copy picks over the Library sees the caption and its two
/// choices below the three what-to-copy choices, the caption below that row's bottom edge, at 100 % and 150 %.
///
/// FALSIFIER (run red): `main_window.slint`, the row's block back above the "RAW + image" row ("under the RAW + image
/// row").
#[test]
fn copy_picks_asks_where_under_the_raw_and_image_row() {
    let many = fixture(1, &[2, 2, 1]);
    let all: Vec<usize> = (0..many.order.photos.len()).collect();
    for scale in [1.0f32, 1.5] {
        let app = crate::test_rig::boot_photo_scaled(1280.0, 800.0, scale);
        let state = crate::test_rig::confirm_state();
        state.tell_library_files(lf::copy_words(&many, &all, 1, crate::support::CopyContent::Both, false));
        confirm_dialog::ask(&app, &state, ConfirmKind::CopyPicks);
        crate::test_rig::flush();
        let content = crate::test_rig::rect_of(&app, "MainWindow::confirmcontent").expect("the RAW + image row");
        let places = crate::test_rig::rect_of(&app, "MainWindow::confirmplaces").expect("the row COPY TO");
        assert!(places.1 >= content.1 + content.3, "{scale}: under the RAW + image row ({places:?} vs {content:?})");
        assert_eq!((places.0, places.2), (content.0, content.2), "{scale}: the same column as the row above it");
    }
}

/// COPY PICKS OVER SEVERAL FOLDERS, END TO END, BOTH PLACES: the dialog opens on "A Picks folder in each folder" with
/// the picked words; the run writes each folder's Picks folder and says so; asked again with "One Picks folder", the
/// words follow the switch while the dialog is open and the run writes the one Picks folder in the top folder. The
/// originals stay.
///
/// FALSIFIERS (run red): `library_file_ops.rs`, `copy_place`: the two places swapped (`redH`); `retell`: the place left
/// out of what the words are told from (`redI`: the words do not follow the switch); `answered`: the progress card's
/// title line dropped ("the progress card's title", NOTICES3).
#[test]
fn copy_picks_over_two_folders_asks_where_and_writes_the_place_chosen() {
    let rig = library_of(&["a", "b"], 2);
    rig.mark(&[("a", 0), ("b", 1)], "p");
    let win = Win::new(&rig);
    win.until(&rig, "the panel's list", |_| rig.view.borrow().review_set().is_some_and(|(_, ranks, _)| ranks.len() == 2));
    win.with(&rig, |w| lf::ask(w, 1));
    assert_eq!(rig.app.get_confirm_kind(), 1, "Copy's dialog");
    let spec = win.spec();
    assert!(spec.places, "two folders below the top folder: the row COPY TO shows");
    assert_eq!((spec.count, spec.title.as_str()), (2, "picks from 2 folders → a Picks folder in each"));
    assert_eq!(spec.body.as_str(), "Each folder gets its own Picks folder with copies of its picks (the RAW + image of each). The originals stay.");
    assert_eq!(win.buttons(), ["Cancel", "Copy picks"]);
    win.answer(&rig, 2);
    assert_eq!(win.said.borrow().as_slice(), ["Copying picks…"]);
    assert_eq!(rig.app.get_web_progress_run_title().as_str(), "Copying 2 picks", "the progress card's title, as the photo view's");
    win.until(&rig, "the copy's notice", |w| !w.notices.borrow().is_empty());
    assert_eq!(win.texts(), ["Copied 2 file(s) → a Picks folder in each of 2 folders"]);
    let picks = |shoot: &str| rig.tree.root.join(shoot).join("Picks");
    assert!(picks("a").join("p000000.jpg").is_file() && picks("b").join("p000001.jpg").is_file());
    assert!(photo(&rig, "a", 0).is_file() && photo(&rig, "b", 1).is_file(), "the originals stay");
    assert!(!rig.tree.root.join("Picks").exists());
    // Again, into the one Picks folder: the words follow the switch while the dialog is open.
    // The first copy's folders can still be on their way into the roll after its walk reports Finished.
    let picked_folders = [picks("a"), picks("b")];
    win.until_settled(&rig, "both of the first copy's folders and the panel's list are current", |shown| {
        picked_folders.iter().all(|path| shown.folders.values().any(|node| node.path.as_path() == path.as_path()))
            && rig.view.borrow().review_set().is_some_and(|(_, ranks, _)| ranks.len() == 2)
    });
    win.with(&rig, |w| lf::ask(w, 1));
    assert_eq!(rig.app.get_confirm_kind(), 1);
    rig.app.set_lib_copy_dest(0);
    win.until(&rig, "the words of the one Picks folder", |w| w.spec().title.as_str() == "picks from 2 folders → one Picks folder");
    let top = rig.tree.root.file_name().unwrap().to_string_lossy().to_string();
    assert_eq!(win.spec().body.as_str(), format!("All copies go into one Picks folder in {top}. The originals stay."));
    win.answer(&rig, 2);
    win.until(&rig, "the second copy's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.texts()[1], format!("Copied 2 file(s) → one Picks folder in {top}"));
    let one = rig.tree.root.join("Picks");
    assert!(one.join("p000000.jpg").is_file() && one.join("p000001.jpg").is_file());
}

/// A completed copy is still the job's until its receipt reaches the roll. Releasing
/// the output with the worker's busy flag lets this intervening return adopt it as NEW.
#[test]
fn arrivals_return_before_copy_receipt_keeps_picks_for_its_own_take_in() {
    let rig = library_of(&["a", "b"], 2);
    rig.mark(&[("a", 0), ("b", 1)], "p");
    let win = Win::new(&rig);
    win.until(&rig, "two picks", |_| rig.view.borrow().review_set().is_some_and(|(_, ranks, _)| ranks.len() == 2));
    win.with(&rig, |w| lf::ask(w, 1));
    win.answer(&rig, 2);
    let end = Instant::now() + Duration::from_secs(10);
    while win.busy.load(Ordering::SeqCst) {
        assert!(Instant::now() < end, "copy worker did not finish");
        std::thread::yield_now();
    }
    let session = rig.view.borrow().session_identity();
    {
        let view = rig.view.borrow();
        let model = &view.session.as_ref().unwrap().model;
        model.new_photo_events().unwrap().verify();
        model.arrivals_barrier();
        assert_eq!(model.pending_photos(), 0);
        view.window_returned();
        model.arrivals_barrier();
    }
    win.until_settled(&rig, "both Picks folders taken in", |s| s.order.photos.len() == 6);
    assert_eq!(rig.view.borrow().session_identity(), session);
    assert!(rig.shown().order.photos.iter().all(|&k| !rig.view.borrow().photo_is_new(k)));
}

/// EMPTY OVER THE LIBRARY: over one Rejected folder the photo view's words; over two, the picked line with one line a
/// Rejected folder and no body; the run sends every Rejected folder's files to the bin, says so, and the button's count
/// is asked again.
///
/// FALSIFIERS (run red): `library_file_ops.rs`, `empty_words`: the several-folder words for one folder too
/// (`folders.len() >= 1`, `redJ`); `empty_result`: `changed` not called (`redK`: the button keeps its old count).
#[test]
fn empty_over_the_library_lists_each_rejected_folder_and_sends_all_to_the_bin() {
    let rig = library_of(&["a", "b", "c"], 2);
    rejected_files(&rig, "a", 2);
    let win = Win::new(&rig);
    win.until(&rig, "the button's count", |_| rig.app.get_lib_count_bin() == 2);
    win.with(&rig, |w| lf::ask(w, 3));
    win.until(&rig, "Empty's dialog", |_| rig.app.get_confirm_kind() == 3);
    let (title, body, label) = crate::support::empty_words(false, 2);
    let spec = win.spec();
    assert_eq!((spec.count, spec.title.as_str(), spec.body.as_str()), (2, title.as_str(), body.as_str()), "one folder: the photo view's words");
    assert!(spec.list.is_empty());
    assert_eq!(win.buttons(), ["Cancel".to_string(), label.clone()]);
    win.answer(&rig, 0);
    assert_eq!(rig.app.get_confirm_kind(), 0);
    assert!(rig.tree.root.join("a").join("Rejected").join("old0.jpg").is_file(), "Cancel changes nothing");
    // A second Rejected folder: the several-folder words.
    rejected_files(&rig, "c", 1);
    win.with(&rig, |w| lf::ask(w, 3));
    win.until(&rig, "Empty's dialog over two folders", |_| rig.app.get_confirm_kind() == 3);
    let spec = win.spec();
    let bin = crate::platform::bin_noun();
    assert_eq!((spec.count, spec.title.to_string()), (3, format!("files in ./Rejected → {bin}, in 2 folders")));
    assert_eq!(spec.body.as_str(), "", "the line, then the list");
    assert_eq!(win.list(), [format!("2 · a{SEP}Rejected"), format!("1 · c{SEP}Rejected")]);
    assert_eq!(win.buttons(), ["Cancel".to_string(), label]);
    win.answer(&rig, 2);
    assert_eq!(win.said.borrow().as_slice(), ["Emptying ./Rejected…"]);
    win.until(&rig, "the empty's notice", |w| !w.notices.borrow().is_empty());
    assert_eq!(win.texts(), [crate::platform::empty_rejected_toast_text(3)]);
    assert!(!win.notices.borrow()[0].recover && !win.notices.borrow()[0].undoable, "an emptied file is not offered back");
    assert!(!rig.tree.root.join("a").join("Rejected").join("old0.jpg").exists() && !rig.tree.root.join("c").join("Rejected").join("old0.jpg").exists());
    assert_eq!(fs::read_dir(&win.bin).unwrap().count(), 3, "all three in the stand-in bin");
    win.settled(&rig);
    win.until(&rig, "the button's count asked again", |_| rig.app.get_lib_count_bin() == 0);
}

/// DELETE OVER THE LIBRARY, BY THE DEL KEY: one photo (the outlined one) opens the built single-photo dialog, whose
/// "Mark as rejected" marks it; several chosen photos of one folder open the built selection dialog; chosen photos of
/// two folders open the heading, the count line, the body and one line a folder, with the built three buttons. The run
/// sends them to the bin, the notice offers Recover, and Recover brings every folder's files back.
///
/// FALSIFIERS (run red): `library_file_ops.rs`, `delete_words`: `rows.len() >= 2` → `> 2` (`redL`: two folders get the
/// one-folder dialog); `answered`: the arm of "Mark as rejected" removed (`redM`); `delete_result`: the stamp not kept
/// on the notice (`redN`); `roll_menu.rs`, `delete_key`: the outlined photo not asked without a choice (`redO`).
#[test]
fn delete_over_the_library_asks_per_folder_sends_to_the_bin_and_recover_brings_all_back() {
    let rig = library_of(&["a", "b", "c"], 3);
    let win = Win::new(&rig);
    // One photo: the outlined one.
    rig.outline(rig.rank_of("a", 2));
    crate::roll_view::menu::delete_key(&rig.app, &rig.view);
    win.until(&rig, "the single-photo dialog", |_| rig.app.get_confirm_kind() == 6);
    let shot = Real::jpeg(&rig.tree.root.join("a"), 2);
    let one = crate::one_delete_words(&crate::support::DeleteRoute::Bin { asks: true }, &shot, 0);
    let spec = win.spec();
    assert!(!spec.show_count && spec.heading.is_empty() && spec.list.is_empty(), "the built single-photo dialog");
    assert_eq!((spec.title.to_string(), spec.body.to_string()), (one.title.clone(), one.body.clone()));
    assert_eq!(win.buttons(), ["Cancel".to_string(), "Mark as rejected".to_string(), one.confirm.clone()]);
    win.answer(&rig, 1);
    assert_eq!(rig.app.get_confirm_kind(), 0);
    rig.frames(2);
    assert!(rig.bits(rig.rank_of("a", 2)) & 16 != 0, "Mark as rejected marked it");
    assert!(photo(&rig, "a", 2).is_file(), "and deleted nothing");
    // Two photos of one folder: the built selection dialog.
    choose(&rig, &[("a", 0), ("a", 1)]);
    crate::roll_view::menu::delete_key(&rig.app, &rig.view);
    win.until(&rig, "the selection dialog", |_| rig.app.get_confirm_kind() == 6);
    let bulk = crate::support::bulk_delete_words(&crate::support::DeleteRoute::Bin { asks: true }, 2, 2, 0);
    let spec = win.spec();
    assert!(!spec.show_count && spec.heading.is_empty() && spec.list.is_empty());
    assert_eq!((spec.title.to_string(), spec.body.to_string()), (bulk.title, bulk.body));
    win.answer(&rig, 0);
    // A third photo, in another folder: the per-folder dialog.
    choose(&rig, &[("b", 0)]);
    crate::roll_view::menu::delete_key(&rig.app, &rig.view);
    win.until(&rig, "the per-folder dialog", |_| rig.app.get_confirm_kind() == 6);
    let bin = crate::platform::bin_noun();
    let spec = win.spec();
    assert_eq!(spec.heading.as_str(), "Delete 3 photos?");
    assert!(spec.show_count && spec.wide);
    assert_eq!((spec.count, spec.title.to_string()), (3, format!("photos → {bin}, from 2 folders")));
    assert_eq!(spec.body.to_string(), format!("Each photo's RAW + image go to the {bin}; you can restore them from there."));
    assert_eq!(win.list(), ["2 · a", "1 · b"]);
    assert_eq!(win.buttons(), ["Cancel".to_string(), "Mark as rejected".to_string(), one.confirm]);
    win.answer(&rig, 2);
    assert_eq!(rig.app.get_confirm_kind(), 0);
    win.until(&rig, "the delete's notice", |w| !w.notices.borrow().is_empty());
    assert_eq!(win.texts(), [format!("Sent 3 file(s) to the {bin}")]);
    assert!(!photo(&rig, "a", 0).exists() && !photo(&rig, "a", 1).exists() && !photo(&rig, "b", 0).exists());
    assert!(photo(&rig, "a", 2).is_file() && photo(&rig, "c", 0).is_file(), "nothing else left");
    let seq = {
        let notices = win.notices.borrow();
        assert!(notices[0].recover && !notices[0].undoable, "the notice offers Recover");
        notices[0].seq.expect("the delete's stamp")
    };
    win.settled(&rig);
    assert!(lf::offers(seq) && lf::any_delete());
    assert!(lf::take_back(true, seq), "the notice's Recover is the Library's");
    win.until(&rig, "the recover's notice", |w| w.notices.borrow().len() == 2);
    assert_eq!(win.texts()[1], format!("Recovered 3 file(s) from the {bin}"));
    assert!(photo(&rig, "a", 0).is_file() && photo(&rig, "a", 1).is_file() && photo(&rig, "b", 0).is_file(), "every folder's files are back");
}

/// THE LIST SCROLLS INSIDE THE DIALOG: three folders show three lines and no scroll bar; nine folders show six lines'
/// height with the app's small scroll bar, and the card stays inside the window with its buttons; in a short window
/// the list is shorter still and the card still ends inside the window.
///
/// FALSIFIERS (run red): `modal_host.slint`, `FolderList`: `height: flbox.preferred-height` (no cap: `redP`);
/// `main_window.slint`: the list's `room` not passed (`redQ`: the short window's card leaves the window).
#[test]
fn a_long_folder_list_scrolls_inside_the_dialog_and_the_card_stays_in_the_window() {
    let lines = |n: usize| (0..n).map(|i| format!("{} · Day {}", i + 1, i + 1).into()).collect::<Vec<slint::SharedString>>();
    let told = |n: usize| LibraryFiles {
        count: 45, enabled: true, heading: "Delete 45 photos?".into(), title: "photos → Recycle Bin, from 9 folders".into(),
        body: "Each photo's RAW + image go to the Recycle Bin; you can restore them from there.".into(), list: lines(n), ..LibraryFiles::default()
    };
    let open = |h: f32, n: usize| {
        let app = boot(1280.0, h);
        let state = crate::test_rig::confirm_state();
        state.tell_library_files(told(n));
        confirm_dialog::ask(&app, &state, ConfirmKind::Delete);
        flush();
        app
    };
    let app = open(800.0, 3);
    let short = crate::test_rig::by_id(&app, "MainWindow::confirmlist");
    assert_eq!(crate::test_rig::count(&app, "FolderList::flbar"), 0, "three lines: no scroll bar");
    let line = (short.3 - 2.0 * 4.0) / 3.0;
    assert!(line > 10.0, "three lines of text ({})", short.3);
    drop(app);
    let app = open(800.0, 9);
    let list = crate::test_rig::by_id(&app, "MainWindow::confirmlist");
    assert!((list.3 - (6.0 * line + 5.0 * 4.0)).abs() < 0.6, "nine folders: six lines' height ({} for a line of {line})", list.3);
    assert_eq!(crate::test_rig::count(&app, "FolderList::flbar"), 1, "the small scroll bar");
    let lowest = crate::test_rig::all(&app, "ActionBtn").iter().filter(|b| b.1 > list.1).map(|b| b.1 + b.3).fold(0.0_f32, f32::max);
    assert!(lowest > list.1 + list.3 && lowest < 800.0, "the buttons stand under the list, inside the window ({lowest})");
    // The wheel scrolls the list inside the dialog.
    let (x, y) = mid(list);
    crate::test_rig::wheel(&app, x, y, -60.0);
    flush();
    assert!(crate::test_rig::by_id(&app, "FolderList::flbox").1 < list.1 - 1.0, "the lines moved up under the wheel");
    drop(app);
    let app = open(440.0, 9);
    let list = crate::test_rig::by_id(&app, "MainWindow::confirmlist");
    assert!(list.3 < 6.0 * line && list.3 >= 2.0 * line, "a short window: fewer lines ({})", list.3);
    let lowest = crate::test_rig::all(&app, "ActionBtn").iter().filter(|b| b.1 > list.1).map(|b| b.1 + b.3).fold(0.0_f32, f32::max);
    assert!(lowest > list.1 && lowest < 440.0, "the card's buttons stay inside the short window ({lowest})");
}

// The tipgeom rig's rows for one surface. The events list and toasts: delete, move and copy results, folds, the bell,
// the last-action row. A child of `tipgeom_tests.rs`, which holds `boot()`, the fixtures and the helpers more than one
// surface shares. The one import is `use super::*;`: an explicit `use crate::test_rig::...` would swap the parent's
// `click`, `frame` and `wheel` for test_rig's different functions of the same names.
use super::*;



/// The fixture for the Delete round's rows: the real `step_notifs` with its own stores, on the real
/// model. `folder` is on screen.
struct NotifRig {
    app: ui::MainWindow,
    now: std::time::Instant,
    cur_dir: std::cell::RefCell<String>,
    live_dir: std::cell::RefCell<String>,
    slot: std::sync::Mutex<Option<crate::support::OpResult>>,
    pending: std::cell::RefCell<Vec<crate::tick::NotifEntry>>,
    log: std::cell::RefCell<std::collections::VecDeque<crate::tick::NotifEntry>>,
    counters: (std::cell::Cell<i32>, std::cell::Cell<i32>, std::cell::Cell<u32>),
    prev: std::cell::Cell<Option<std::time::Instant>>,
    model: slint::VecModel<ui::NotifRow>,
    busy: std::sync::atomic::AtomicBool,
    toast_dir: std::cell::RefCell<String>,
    counts_unread: std::cell::Cell<bool>,
    history: std::cell::RefCell<crate::support::FileHistory>,
    move_armed: std::cell::Cell<Option<u64>>,
    undo: std::cell::RefCell<crate::support::UndoRedo>,
    landing_name: std::cell::RefCell<Option<crate::support::Named>>,
    reread: std::cell::RefCell<crate::file_queue::Reread>,
    /// How much time has passed in this row: `pass`.
    later: std::cell::Cell<std::time::Duration>,
    /// Commit 10: the real queue, for a Recover's press, on [`BinTakesAll`].
    queue: crate::file_queue::FileQueue,
    /// The ids of the list a press's photos stand first in: a star's step and the press that takes
    /// its photo name it by the same id.
    ids: std::sync::Arc<crate::identity::ShotIndex>,
}

/// A photo for these rows, RAW + JPEG if `pair`.
fn notif_photo(name: &str, pair: bool) -> crate::Shot {
    crate::Shot {
        id: 0, name: name.into(), raw: pair.then(|| std::path::PathBuf::from(format!("D:/shoot/{name}.CR3"))), jpg: Some(std::path::PathBuf::from(format!("D:/shoot/{name}.JPG"))),
        has_raw: pair, has_jpg: true, kind: falcon_decode::SrcKind::Jpeg, cloud_placeholder: false, sniffed: None,
    }
}

/// A bin that takes everything it's given.
struct BinTakesAll;
impl crate::file_queue::FileIo for BinTakesAll {
    fn barrier(&self, _: &std::path::Path) {}
    fn list_files(&self, targets: &[crate::Shot]) -> Vec<std::path::PathBuf> {
        targets.iter().flat_map(|s| [s.raw.clone(), s.jpg.clone()]).flatten().collect()
    }
    fn recycle(&self, paths: &[std::path::PathBuf]) -> crate::file_queue::Recycled {
        crate::file_queue::Recycled {
            files: paths.to_vec(), confirmed: true,
            #[cfg(target_os = "macos")]
            trash_paths: Vec::new(),
        }
    }
    /// Commit 10: a for-good press "goes" as the job is told, and nothing is deleted.
    fn remove_for_good(&self, files: &[std::path::PathBuf]) -> (usize, usize, Vec<std::path::PathBuf>, String) {
        (files.len(), 0, files.to_vec(), String::new())
    }
    /// Commit 10: a Recover's job, with no bin to read.
    fn restore(&self, _name: &str, shown: &str, sent: &crate::support::DeleteOutcome) -> (usize, String) {
        (sent.files.len(), format!("Recovered {shown}"))
    }
}

impl NotifRig {
    fn new(folder: &str) -> Self {
        Self {
            app: boot(), now: std::time::Instant::now(),
            cur_dir: Default::default(), // empty, so no open-folder heartbeat on disk
            live_dir: std::cell::RefCell::new(folder.to_string()),
            slot: std::sync::Mutex::new(None), pending: Default::default(), log: Default::default(),
            counters: Default::default(), prev: Default::default(), model: Default::default(),
            busy: Default::default(), toast_dir: Default::default(), counts_unread: Default::default(),
            history: Default::default(), move_armed: Default::default(), undo: Default::default(),
            landing_name: Default::default(), reread: Default::default(), later: Default::default(),
            queue: crate::file_queue::FileQueue::with_runner(Box::new(|job| crate::file_queue::run_job(job, &BinTakesAll))),
            ids: crate::identity::test_ids(8),
        }
    }

    /// The id of the photo at `place` of the list the presses address.
    fn id(&self, place: usize) -> crate::identity::ShotId {
        self.ids.id_at(place).expect("the rig's list has eight places")
    }

    fn tick(&self) {
        crate::operation_notices::step_notifs(
            &self.app, self.now + self.later.get(), &self.cur_dir, &self.live_dir, &self.slot, &self.pending, &self.log,
            &self.counters.0, &self.counters.1, &self.counters.2, &self.model, &self.busy, &self.toast_dir,
            &self.counts_unread, &self.prev, &self.history, &|| self.move_armed.take(),
        );
    }

    fn rows(&self) -> Vec<ui::NotifRow> {
        use slint::Model;
        (0..self.model.row_count()).filter_map(|i| self.model.row_data(i)).collect()
    }

    /// What the handler does for a delete of `photo`, and the tick that folds its result.
    fn delete(&self, photo: &str, seq: u64) {
        let file = std::path::PathBuf::from(format!("{}/{photo}.JPG", self.live_dir.borrow()));
        self.history.borrow_mut().push_delete(crate::support::DeleteRecord::for_test(&self.live_dir.borrow(), photo, 0, vec![file], seq, Vec::new()));
        self.pending.borrow_mut().push(crate::operation_notices::delete_result_entry(format!("Sent {photo}"), 0, &self.live_dir.borrow(), true, seq, self.now));
        self.tick();
    }

    /// Time passing, and the tick after it.
    fn pass(&self, ms: u64) {
        self.later.set(self.later.get() + std::time::Duration::from_millis(ms));
        self.tick();
    }

    /// The press of a delete, the real one: the record, the steps, the newest press. Its job comes back to
    /// report, which is when its result reaches the tick.
    fn press(&self, seq: u64, photos: &[crate::Shot]) -> crate::file_queue::FileJob {
        self.press_on("D:/shoot", seq, photos, crate::support::DeleteRoute::Bin { asks: false })
    }

    /// The same in `dir`, by `route`.
    fn press_on(&self, dir: &str, seq: u64, photos: &[crate::Shot], route: crate::support::DeleteRoute) -> crate::file_queue::FileJob {
        let (name, count) = if let [one] = photos { (one.name.clone(), 0) } else { (format!("{} photos", photos.len()), photos.len()) };
        let press = crate::file_queue::TakeOut { dir: dir.into(), gen: 1, name, photos: count, targets: photos.iter().cloned().enumerate().collect(), route };
        crate::file_queue::press_delete(&self.history, &self.undo, seq, press, &self.ids, Vec::new()).expect("ordinary folder delete remains editable")
    }

    fn deleted_on(&self, dir: &str, seq: u64, photos: &[crate::Shot], route: crate::support::DeleteRoute) {
        let job = self.press_on(dir, seq, photos, route);
        self.report(job);
        self.tick();
    }

    /// Commit 10, `on_recover_delete` from its press on: a row's or the card's Recover and Ctrl+Z all reach it.
    /// The record by its stamp, then its line leaves its fold, or stays dimmed with the panel open. The handler's
    /// own lines are pinned by `the_folds_handlers_are_wired`.
    fn recover(&self, seq: u64) -> bool {
        let pressed = crate::file_queue::press_recover(&self.history, &self.queue, seq, 0, self.now);
        if pressed {
            crate::operation_notices::taken_back(&mut self.log.borrow_mut(), seq, None, self.app.get_notif_open());
            self.rebuild();
        }
        pressed
    }

    /// `on_recover_line`: a fold line's own Recover, `stamp` the new act stamp it may take.
    fn recover_line(&self, seq: u64, photo: &str, stamp: u64) -> bool {
        let live = self.live_dir.borrow().clone();
        let Some((take, photo)) = crate::operation_notices::line_recover_target(&self.history, seq, photo, &live, || stamp) else { return false };
        let pressed = self.recover(take);
        if let Some(photo) = photo.filter(|_| pressed && !self.history.borrow().has_delete(take)) {
            crate::operation_notices::taken_back(&mut self.log.borrow_mut(), seq, Some(&photo), self.app.get_notif_open());
            self.rebuild();
        }
        pressed
    }

    /// The arrow on the row at `row`: `notif-fold`, by the row's own fold id.
    fn toggle(&self, row: usize) {
        let id = self.rows()[row].fold_id;
        assert!(crate::operation_notices::toggle_fold(&mut self.log.borrow_mut(), id as u64), "row {row} folds");
        self.rebuild();
    }

    /// The open fold's lines at `row`: the name as shown, the label, its delete, Recover, dimmed.
    fn lines(&self, row: usize) -> Vec<(String, String, i32, bool, bool)> {
        use slint::Model;
        let lines = self.rows()[row].lines.clone();
        (0..lines.row_count()).filter_map(|i| lines.row_data(i)).map(|l| (l.title.to_string(), l.tag.to_string(), l.seq, l.recover, l.recovered)).collect()
    }

    /// Each row: its words, its stamp, its own Recover, how many lines its fold has.
    fn folds(&self) -> Vec<(String, i32, bool, i32)> {
        self.rows().iter().map(|r| (r.text.to_string(), r.seq, r.recover, r.fold)).collect()
    }

    /// The jobs the queue has run since, once it's quiet: each Recover's files, by name.
    fn recovered_files(&self) -> Vec<Vec<String>> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !self.queue.quiet() {
            assert!(std::time::Instant::now() < deadline, "the queue goes quiet");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.queue.take_results().into_iter().filter_map(|done| match done {
            crate::file_queue::FileDone::Recover { files, .. } => Some(files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect()),
            _ => None,
        }).collect()
    }

    /// A job runs on a bin that takes all, and its report is folded as the tick's top does. The next
    /// tick puts it on the card.
    fn report(&self, job: crate::file_queue::FileJob) {
        let done = crate::file_queue::run_job(job, &BinTakesAll);
        let to = crate::file_queue::FoldTo { history: &self.history, pending: &self.pending, landing_name: &self.landing_name, reread: &self.reread };
        crate::file_queue::fold_file_done(done, &to, self.now);
    }

    fn deleted(&self, seq: u64, photos: &[crate::Shot]) {
        let job = self.press(seq, photos);
        self.report(job);
        self.tick();
    }

    fn card(&self) -> (String, i32, bool) {
        (self.app.get_toast_text().to_string(), self.app.get_toast_seq(), self.app.get_toast_recover())
    }

    /// The panel's own refresh, as opening it or the 1 s timer runs it.
    fn rebuild(&self) {
        crate::operation_notices::rebuild_notif_model(&self.model, &self.log.borrow(), self.now, &self.live_dir.borrow());
    }
}

/// The round's decision 6: older rows keep a working Recover while their photo is still in the bin. Del
/// ANT, Del BEE, Del CAT. Each row offers its own record, and the card names its own, so taking the
/// older one brings back that photo. The others stay lit, and the newest is still what Ctrl+Z reaches.
/// Another folder keeps every record and offers none, and coming back offers them again.
///
/// FALSIFIER (L28): demote older rows in step_notifs' fold: the first row. `take_delete` ignores the
/// stamp, or `retire_row_offer` clears every row: the third. Drop `e.dir == live_dir` from
/// `rebuild_notif_model`: the folder rows.
#[test]
fn older_row_recover_takes_its_own_photo() {
    let rig = NotifRig::new("D:/shoot");
    let (ant, bee, cat) = (1, 2, 3);
    rig.delete("ANT", ant);
    rig.delete("BEE", bee);
    rig.delete("CAT", cat);
    let offers = || rig.rows().iter().map(|r| (r.text.to_string(), r.seq, r.recover)).collect::<Vec<_>>();
    let row = |photo: &str, seq: u64, lit: bool| (format!("Sent {photo}"), seq as i32, lit);
    assert_eq!(offers(), [row("CAT", cat, true), row("BEE", bee, true), row("ANT", ant, true)], "every row offers its own");
    assert_eq!(rig.app.get_toast_seq(), cat as i32, "the card names its own");

    // The oldest row's Recover: what `on_recover_delete` does with the stamp the pill passes.
    let taken = rig.history.borrow_mut().take_delete(ant).expect("ANT is in the bin");
    assert_eq!(taken.files(), [std::path::PathBuf::from("D:/shoot/ANT.JPG")], "ANT's files, not the newest delete's");
    crate::tick::retire_row_offer(&mut rig.log.borrow_mut(), ant);
    rig.rebuild();
    assert_eq!(offers(), [row("CAT", cat, true), row("BEE", bee, true), row("ANT", ant, false)], "only ANT's row stops offering");
    assert_eq!(crate::support::live_undo_arm(None, rig.history.borrow().delete_arm("D:/shoot"), "D:/shoot", None), Some(crate::support::UndoArm::Delete(cat)), "CAT is still what Ctrl+Z reaches");

    // A row in the middle next, then the newest: out of order all the way.
    assert_eq!(rig.history.borrow_mut().take_delete(bee).map(|r| r.name), Some("BEE".to_string()));
    crate::tick::retire_row_offer(&mut rig.log.borrow_mut(), bee);
    rig.rebuild();
    assert_eq!(offers(), [row("CAT", cat, true), row("BEE", bee, false), row("ANT", ant, false)]);

    // Another folder keeps the record, and the row offers nothing there.
    *rig.live_dir.borrow_mut() = "E:/other".to_string();
    rig.rebuild();
    assert_eq!(offers(), [row("CAT", cat, false), row("BEE", bee, false), row("ANT", ant, false)], "nothing can come back into another folder");
    *rig.live_dir.borrow_mut() = "D:/shoot".to_string();
    rig.rebuild();
    assert_eq!(offers()[0], row("CAT", cat, true), "and coming back offers it again");
}

/// R17: a job's working message goes when the job has reported. On the card, it comes down, unless
/// something else has taken the card by then. With the panel open it was a row, and the row goes, so no
/// "Recovering" stands forever beside the photo that came back.
///
/// FALSIFIER (L28): `retire_working_message` leaves the card or the row: its row. It takes any card down:
/// the row where a result has taken the card. It removes by words without the severity: the red row.
#[test]
fn the_working_message_goes_with_its_job() {
    let rig = NotifRig::new("D:/shoot");
    let (toast_left, words) = (&rig.counters.1, "Recovering ANT…");
    let say = || crate::say_edit_result(&rig.app, &rig.counts_unread, toast_left, &rig.pending, "D:/shoot", words, 10_000, None);
    let retire = || crate::operation_notices::retire_working_message(&rig.app, words, &rig.log, &rig.model, rig.now, "D:/shoot", toast_left, &rig.counts_unread);

    // The card: up, and down with the job.
    say();
    assert!(rig.app.get_toast_show());
    assert_eq!(rig.app.get_toast_text(), words);
    assert!(rig.log.borrow().is_empty() && rig.pending.borrow().is_empty(), "it's no row");
    retire();
    assert!(!rig.app.get_toast_show(), "it goes with the job");

    // A result has taken the card already: that stays.
    say();
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::new("Recovered ANT", 1, rig.now).in_dir("D:/shoot"));
    rig.tick();
    assert_eq!(rig.app.get_toast_text(), "Recovered ANT");
    retire();
    assert!(rig.app.get_toast_show(), "the result stays up");

    // The panel open: a row, and it goes, leaving the rows around it. Red words stay, even the same ones.
    rig.app.set_notif_open(true);
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::new(words, 3, rig.now).in_dir("D:/shoot"));
    rig.tick();
    say();
    rig.tick();
    let texts = || rig.rows().iter().map(|r| (r.text.to_string(), r.kind)).collect::<Vec<_>>();
    assert_eq!(texts(), [(words.to_string(), 0), (words.to_string(), 3), ("Recovered ANT".to_string(), 1)], "the working row on top");
    retire();
    assert_eq!(texts(), [(words.to_string(), 3), ("Recovered ANT".to_string(), 1)], "only the working row went");
}

/// R14, on the real card and rows: the bin check's amber line takes the card, the delete it's about stops
/// offering Recover on its row and on the card, and the other delete's row keeps its own.
///
/// FALSIFIER (L28): `fold_bin_check` doesn't retire the row: the rows' pills. The line goes out as anything but a
/// warning: its kind. It isn't tagged with its folder: `Show` opens the wrong one, by the row's `dir`. It isn't
/// marked as a delete's: the last row's "+1".
#[test]
fn the_bin_checks_amber_line_takes_the_card_and_the_pill() {
    let rig = NotifRig::new("D:/shoot");
    rig.delete("ANT", 1);
    rig.delete("BEE", 2);
    assert!(rig.app.get_toast_recover(), "the card offers BEE's Recover");
    let (landing_name, reread) = (Default::default(), Default::default());
    let to = crate::file_queue::FoldTo { history: &rig.history, pending: &rig.pending, landing_name: &landing_name, reread: &reread };
    let found = vec![crate::file_queue::BinFound { seq: 1, missing: vec![std::path::PathBuf::from("D:/shoot/ANT.JPG")] }];
    assert!(crate::file_queue::fold_bin_check(found, &to, &rig.log, rig.now));
    assert!(reread.borrow().wanted_or_running(), "a reread tells the truth about the folder, and hands back any steps");
    rig.tick();
    // The line names the platform's own bin ("Trash" on the Mac).
    let words = format!("ANT isn't in the {}, so it can't be brought back.", crate::platform::bin_noun());
    let words = words.as_str();
    assert_eq!(rig.app.get_toast_text(), words, "it takes the card");
    assert!(!rig.app.get_toast_recover(), "with no pill");
    assert_eq!(rig.rows().iter().map(|r| (r.text.to_string(), r.kind, r.recover)).collect::<Vec<_>>(), [
        (words.to_string(), 2, false), ("Sent BEE".to_string(), 1, true), ("Sent ANT".to_string(), 1, false),
    ], "ANT's row stops offering, and BEE's doesn't");
    assert_eq!(rig.log.borrow()[0].dir, "D:/shoot", "tagged with its folder");
    assert!(!rig.history.borrow().has_delete(1) && rig.history.borrow().has_delete(2));
    // Over a card of another kind: it's about a delete, so there's no "+N" on it (R29).
    rig.pass(8_001);
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::info("a card up", rig.now));
    rig.tick();
    let found = vec![crate::file_queue::BinFound { seq: 2, missing: vec![std::path::PathBuf::from("D:/shoot/BEE.JPG")] }];
    crate::file_queue::fold_bin_check(found, &to, &rig.log, rig.now);
    rig.tick();
    assert_eq!((rig.app.get_toast_kind(), rig.app.get_toast_more()), (2, 0));
}

/// A Move rejected's row and card name the move that result armed, so an older move keeps its own Undo
/// and a second one doesn't take it over. A re-move with nothing to do armed nothing, so it offers
/// nothing, even with an older move still there. The card's Undo goes when its own move has.
///
/// FALSIFIER (L28): demote older rows at the result drain: the second row. Tag the result with the newest
/// move instead of asking which it armed: the no-op row. Ask `can-undo-move` in the countdown: the last
/// row (another move is still live).
#[test]
fn a_moves_result_names_the_move_it_armed() {
    let rig = NotifRig::new("D:/shoot");
    let moved = |seq: Option<u64>| {
        if let Some(seq) = seq {
            rig.history.borrow_mut().push_move(crate::support::MoveRecord {
                tracking: Default::default(),
                folder: "D:/shoot".to_string(),
                pairs: vec![(std::path::PathBuf::from("D:/shoot/ANT.JPG"), std::path::PathBuf::from("D:/shoot/Rejected/ANT.JPG"))],
                seq,
                steps: Vec::new(),
                subject: "ANT".to_string(),
            });
        }
        rig.move_armed.set(seq);
        *rig.slot.lock().unwrap() = Some(("Moved".to_string(), crate::support::OpSeverity::from_err(false), 1, Some("D:/shoot".to_string())));
        rig.tick();
    };
    moved(Some(1));
    moved(Some(2));
    let offers = || rig.rows().iter().map(|r| (r.seq, r.undoable)).collect::<Vec<_>>();
    assert_eq!(offers(), [(2, true), (1, true)], "each row its own move");
    assert_eq!((rig.app.get_toast_seq(), rig.app.get_toast_undoable()), (2, true), "and the card too");
    *rig.live_dir.borrow_mut() = "E:/other".to_string();
    rig.rebuild();
    assert_eq!(offers(), [(2, false), (1, false)], "another folder offers nothing");
    *rig.live_dir.borrow_mut() = "D:/shoot".to_string();
    rig.rebuild();
    assert_eq!(offers(), [(2, true), (1, true)], "and coming back offers them again");
    moved(None);
    assert_eq!(offers(), [(-1, false), (2, true), (1, true)], "a re-move with nothing to do armed nothing");
    assert!(!rig.app.get_toast_undoable());
    // Now a move whose card is up, taken back from elsewhere, with an older move still there.
    moved(Some(3));
    assert_eq!((rig.app.get_toast_seq(), rig.app.get_toast_undoable()), (3, true));
    rig.tick();
    assert!(rig.app.get_toast_show(), "its move is still there");
    rig.history.borrow_mut().take_move(3);
    rig.tick();
    assert!(!rig.app.get_toast_show(), "its Undo has nothing to take back, though an older move can still be undone");
}

/// The move finishes after B has landed. B already has an Undo of its own, so a global
/// can-undo-move switch alone would light A's button in B.
#[test]
fn late_transfer_card_keeps_show_while_undo_waits_for_its_folder() {
    let rig = NotifRig::new("D:/B");
    rig.app.set_can_undo_move(true);
    for (folder, seq) in [("D:/B", 1), ("D:/A", 2)] {
        rig.history.borrow_mut().push_move(crate::support::MoveRecord {
            tracking: Default::default(),
            folder: folder.into(), seq, steps: vec![], subject: "ANT".into(),
            pairs: vec![(format!("{folder}/ANT.JPG").into(), format!("{folder}/Rejected/ANT.JPG").into())],
        });
    }
    rig.move_armed.set(Some(2));
    *rig.slot.lock().unwrap() = Some(("Moved".into(), crate::support::OpSeverity::Clean, 1, Some("D:/A".into())));
    rig.tick();
    let show = std::path::Path::new("D:/A").join("Rejected");
    assert!(rig.app.get_toast_show(), "the whole result must not disappear in B");
    assert_eq!(std::path::Path::new(rig.app.get_toast_reveal_path().as_str()), show);
    assert_eq!(std::path::Path::new(rig.rows()[0].reveal_path.as_str()), show);
    assert!(!rig.app.get_toast_undoable() && !rig.rows()[0].undoable);
    *rig.live_dir.borrow_mut() = "D:/A".into();
    rig.rebuild();
    rig.tick();
    assert!(rig.rows()[0].undoable && rig.rows()[0].seq == 2);
    assert!(rig.app.get_toast_show() && rig.app.get_toast_undoable());
    rig.history.borrow_mut().take_move(2);
    rig.tick();
    assert!(!rig.app.get_toast_show(), "taking back the move retires the card");
}

/// R9, in the shape it has while results still fold on the interface thread: a Ctrl+Z pressed before a
/// delete's result is folded has taken the record. A lit Recover would do nothing, so the clean "Sent"
/// goes, card and row: the person reads only that the photo came back. A failure still speaks, with no
/// pill. A delete whose record is still there is untouched.
///
/// FALSIFIER (L28): `delete_result_still_true` always keeps the entry: the first row. It drops a failure
/// too: the partial row. It clears the pill of a record that's there: the last.
#[test]
fn a_recover_pill_never_lights_for_a_taken_record() {
    let rig = NotifRig::new("D:/shoot");
    let result = |fail: usize, seq: u64| crate::operation_notices::delete_result_entry("Sent ANT", fail, "D:/shoot", true, seq, rig.now);

    // Del ANT, then Ctrl+Z before the tick: the record has gone by the time the result folds.
    rig.pending.borrow_mut().push(result(0, 1));
    rig.tick();
    assert!(rig.rows().is_empty(), "no row for a delete already taken back");
    assert!(!rig.app.get_toast_show(), "and no card");
    assert_eq!(rig.counters.0.get(), 0, "and nothing to count");

    // Part of a pair failed, and the part that went has been taken back: the failure still speaks.
    rig.pending.borrow_mut().push(result(1, 2));
    rig.tick();
    assert_eq!(rig.rows().iter().map(|r| (r.kind, r.recover)).collect::<Vec<_>>(), [(3, false)], "red, with no pill");
    assert!(!rig.app.get_toast_recover());

    // The ordinary case, once the red line has had its seconds, and a row with no way back at all.
    rig.pass(9_000);
    rig.delete("BEE", 3);
    assert!(rig.app.get_toast_recover(), "its record is there");
    assert!(rig.rows()[0].recover);
    rig.pending.borrow_mut().push(crate::operation_notices::delete_result_entry("Couldn't delete", 1, "D:/shoot", false, 9, rig.now));
    rig.tick();
    assert_eq!(rig.rows().len(), 3, "a failure with no record is untouched");
}

/// R29 (owner chose B): "every clean delete replaces the card, so there's always a name to read". About 3 s,
/// naming the photo, with Recover, with no "+N" whatever came before, and a plain content swap. It replaces
/// other info cards too, Move rejected's included, whose Undo stays on its row.
///
/// FALSIFIER (L28): clean deletes keep the Recover rung: the 3 s. A delete's "+N" counts as today: a chip, on the
/// clean row and the red row. A card over a clean delete's counts it: the info row's chip. The pill or the role isn't
/// set from the entry: its row. The swap hides the card first: `toast_show` isn't the only proof, so the slint's
/// REPLACE note stands.
#[test]
fn a_clean_delete_replaces_the_card() {
    let rig = NotifRig::new("D:/shoot");
    // One after another at a fast pace, a beat apart: each names its photo, for 3 s from its own press.
    for (photo, seq) in [("ANT", 1), ("BEE", 2), ("CAT", 3)] {
        rig.deleted(seq, &[notif_photo(photo, false)]);
        assert_eq!(rig.card(), (crate::platform::sent_one_text(photo), seq as i32, true), "{photo}");
        assert_eq!(rig.counters.1.get(), 3_000, "{photo}: about 3 s");
        assert_eq!(rig.app.get_toast_more(), 0, "{photo}: no +N");
        assert_eq!(rig.app.get_toast_kind(), 1, "{photo}: no alarm");
        rig.pass(1_000);
        assert!(rig.app.get_toast_show(), "{photo}: still up a second later");
    }
    rig.pass(1_999);
    assert!(rig.app.get_toast_show(), "CAT, nearly 3 s on");
    rig.pass(2);
    assert!(!rig.app.get_toast_show(), "and then it goes");

    // Over Move rejected's card: the delete takes the card, and the Undo stays on its row.
    rig.history.borrow_mut().push_move(crate::support::MoveRecord { tracking: Default::default(), folder: "D:/shoot".to_string(), pairs: vec![("D:/shoot/DOG.JPG".into(), "D:/shoot/Rejected/DOG.JPG".into())], seq: 4, steps: Vec::new(), subject: "DOG".to_string() });
    rig.move_armed.set(Some(4));
    *rig.slot.lock().unwrap() = Some(("Moved DOG".to_string(), crate::support::OpSeverity::from_err(false), 1, Some("D:/shoot".to_string())));
    rig.tick();
    assert!(rig.app.get_toast_undoable(), "premise: Move rejected's card, with its Undo");
    rig.deleted(5, &[notif_photo("EEL", false)]);
    assert_eq!(rig.card(), (crate::platform::sent_one_text("EEL"), 5, true));
    assert!(!rig.app.get_toast_undoable(), "the card is about EEL now");
    assert_eq!(rig.app.get_toast_more(), 0, "with no +N, though a card was up");
    assert!(rig.rows().iter().any(|r| r.seq == 4 && r.undoable), "the Undo stays on its row");
    assert!(rig.history.borrow().move_live(4, "D:/shoot"), "and on Ctrl+Z");

    // A delete that went wrong is a delete's card too: R29, "Delete cards always set `toast_more` to 0".
    rig.pass(3_001);
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::info("a card up", rig.now));
    rig.tick();
    rig.pending.borrow_mut().push(crate::operation_notices::delete_result_entry("Couldn't delete GNU", 1, "D:/shoot", false, 9, rig.now));
    rig.tick();
    assert_eq!((rig.app.get_toast_kind(), rig.app.get_toast_more()), (3, 0), "no +N on a red delete line");
    rig.pass(8_001);

    // A plain info card, then a delete, then a card over the delete: nothing was superseded either way.
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::info("a background copy finished", rig.now));
    rig.tick();
    assert_eq!(rig.app.get_toast_more(), 0);
    rig.deleted(6, &[notif_photo("FOX", false)]);
    assert_eq!(rig.card().0, crate::platform::sent_one_text("FOX"));
    assert_eq!(rig.app.get_toast_more(), 0);
    assert_eq!(rig.app.get_toast_role(), crate::operation_notices::CARD_CLEAN_DELETE);
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::info("a second card", rig.now));
    rig.tick();
    assert_eq!(rig.app.get_toast_more(), 0, "a clean delete's card isn't a notification it superseded");
    // A "+1" that other cards have run up: a delete's card clears it.
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::info("a third card", rig.now));
    rig.tick();
    assert_eq!(rig.app.get_toast_more(), 1, "premise: that's a card it superseded");
    rig.deleted(10, &[notif_photo("HEN", false)]);
    assert_eq!(rig.app.get_toast_more(), 0, "no +N on a delete");
}

/// R29, R31: a red or amber line is never replaced by a clean delete in its full 8 or 10 s: the clean delete
/// joins the list quietly. When the line's time is up, the next clean delete has the card again.
///
/// FALSIFIER (L28): drop `problem_up`: the first row. Read `kind == 3` for it: the amber row. It joins nothing:
/// the rows. The model isn't rebuilt with no card to raise: the rows, too.
#[test]
fn a_clean_delete_never_replaces_a_red_line() {
    let rig = NotifRig::new("D:/shoot");
    let red = "Couldn't delete BEE, another program may have it open. It's still in the folder.";
    rig.pending.borrow_mut().push(crate::operation_notices::delete_result_entry(red, 1, "D:/shoot", false, 1, rig.now));
    rig.tick();
    assert_eq!((rig.app.get_toast_text().as_str(), rig.app.get_toast_kind(), rig.counters.1.get()), (red, 3, 8_000));
    // Three clean deletes behind it, the last with most of its time gone.
    rig.deleted(2, &[notif_photo("ANT", false)]);
    rig.deleted(3, &[notif_photo("CAT", false)]);
    rig.pass(7_900);
    rig.deleted(4, &[notif_photo("DOG", false)]);
    assert_eq!(rig.app.get_toast_text().as_str(), red, "the red line holds its seconds");
    // Commit 10 (R32): they're one run above the red row, each line with its own Recover.
    assert_eq!(rig.rows().iter().map(|r| (r.text.to_string(), r.kind, r.recover)).collect::<Vec<_>>(), [
        (crate::platform::sent_run_text(3), 1, false), (red.to_string(), 3, false),
    ], "and each joins the list");
    rig.toggle(0);
    assert_eq!(rig.lines(0).iter().map(|l| (l.0.as_str(), l.2, l.3)).collect::<Vec<_>>(), [("DOG", 4, true), ("CAT", 3, true), ("ANT", 2, true)], "with its own Recover");
    rig.pass(101);
    assert!(!rig.app.get_toast_show(), "its 8 s are up");
    rig.deleted(5, &[notif_photo("EEL", false)]);
    assert_eq!(rig.card().0, crate::platform::sent_one_text("EEL"), "and the next delete has the card");

    // Amber, the same. And a clean delete's own card gives way to a line that speaks up.
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::warn("ANT isn't in the Recycle Bin, so it can't be brought back.", rig.now));
    rig.tick();
    assert_eq!(rig.app.get_toast_kind(), 2, "the amber line takes a clean delete's card");
    rig.deleted(6, &[notif_photo("FOX", false)]);
    assert_eq!(rig.app.get_toast_kind(), 2, "and holds it");
    assert_ne!(rig.card().0, crate::platform::sent_one_text("FOX"));

    // A red with a Recover in its 10 s, the same.
    rig.pass(8_001);
    rig.history.borrow_mut().push_delete(crate::support::DeleteRecord::for_test("D:/shoot", "GNU", 0, Vec::new(), 7, Vec::new()));
    rig.pending.borrow_mut().push(crate::operation_notices::delete_result_entry("Sent the RAW of GNU", 1, "D:/shoot", true, 7, rig.now));
    rig.tick();
    assert_eq!(rig.counters.1.get(), 10_000);
    rig.pass(9_900);
    rig.deleted(8, &[notif_photo("HEN", false)]);
    assert_eq!(rig.card(), ("Sent the RAW of GNU".to_string(), 7, true));
}

/// R31: a clean delete's Recover ranks no higher than its words. A red in the same tick has the card, in either
/// order, and the Recover is still on its row and on Ctrl+Z.
///
/// FALSIFIER (L28): pass `e.undoable || e.recover` to `toast_pick`: the first row. Rank it below a plain info
/// by dropping it from what may raise: the last.
#[test]
fn a_red_in_the_same_tick_takes_the_card_from_a_clean_deletes_recover() {
    let rig = NotifRig::new("D:/shoot");
    let (clean, red) = (crate::platform::sent_one_text("ANT"), "Couldn't delete BEE, another program may have it open. It's still in the folder.");
    let clean_entry = |seq| crate::operation_notices::delete_result_entry(clean.as_str(), 0, "D:/shoot", true, seq, rig.now);
    let red_entry = |seq| crate::operation_notices::delete_result_entry(red, 1, "D:/shoot", false, seq, rig.now);
    rig.history.borrow_mut().push_delete(crate::support::DeleteRecord::for_test("D:/shoot", "ANT", 0, Vec::new(), 1, Vec::new()));
    rig.pending.borrow_mut().push(clean_entry(1));
    rig.pending.borrow_mut().push(red_entry(2));
    rig.tick();
    assert_eq!(rig.app.get_toast_text().as_str(), red, "clean, then red");
    rig.pass(9_000);
    assert!(!rig.app.get_toast_show());
    rig.history.borrow_mut().push_delete(crate::support::DeleteRecord::for_test("D:/shoot", "ANT", 0, Vec::new(), 3, Vec::new()));
    rig.pending.borrow_mut().push(red_entry(4));
    rig.pending.borrow_mut().push(clean_entry(3));
    rig.tick();
    assert_eq!(rig.app.get_toast_text().as_str(), red, "red, then clean");
    assert!(!rig.app.get_toast_recover(), "and its pill isn't on the red");
    assert!(rig.rows().iter().filter(|r| r.recover).count() == 2, "it's on each row");
    rig.pass(9_000);

    // An info in the same tick isn't a problem: the newer has the card, as ever.
    rig.history.borrow_mut().push_delete(crate::support::DeleteRecord::for_test("D:/shoot", "ANT", 0, Vec::new(), 5, Vec::new()));
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::info("an info", rig.now));
    rig.pending.borrow_mut().push(clean_entry(5));
    rig.tick();
    assert_eq!(rig.card(), (clean.clone(), 5, true));
}

/// R30: "clean deletes never light it. Only red and amber lines do." Single or selection, by either route:
/// no count, no badge, and an × on the card has nothing to take off. A later red lights it by exactly one.
///
/// FALSIFIER (L28): count `added` for the badge: the first row. Set `toast_counts_unread` true for a clean
/// card: its assert, so the × would discount a red's. Skip the count for a red that arrives with cleans: the batch row.
#[test]
fn clean_deletes_never_light_the_bell() {
    let rig = NotifRig::new("D:/shoot");
    let (unread, lit) = (&rig.counters.0, |rig: &NotifRig| (rig.counters.0.get(), rig.app.get_notif_unread()));
    rig.deleted(1, &[notif_photo("ANT", false)]);
    rig.deleted(2, &[notif_photo("BEE", true)]);
    rig.deleted(3, &[notif_photo("CAT", false), notif_photo("DOG", false), notif_photo("EEL", false)]);
    assert_eq!(rig.app.get_toast_text().to_string(), crate::platform::sent_selected_text(3), "a selection's clean delete too");
    assert_eq!(lit(&rig), (0, 0), "nothing asks for attention");
    assert!(!rig.counts_unread.get(), "and an × would take nothing off");
    // A delete that went for good, by the same route, with no record: it's clean too.
    rig.pending.borrow_mut().push(crate::operation_notices::delete_result_entry(crate::platform::deleted_one_text(crate::platform::GoneFrom::Drive, "FOX"), 0, "D:/shoot", false, 4, rig.now));
    rig.tick();
    assert_eq!(rig.app.get_toast_text().to_string(), crate::platform::deleted_one_text(crate::platform::GoneFrom::Drive, "FOX"));
    assert_eq!((lit(&rig), rig.counts_unread.get(), rig.counters.1.get()), ((0, 0), false, 3_000), "its card is short too, with nothing to light");

    // A red lights it, and a clean delete behind it adds nothing.
    rig.pending.borrow_mut().push(crate::operation_notices::delete_result_entry("Couldn't delete GNU", 1, "D:/shoot", false, 5, rig.now));
    rig.tick();
    assert_eq!(lit(&rig), (1, 1), "only the red");
    assert!(rig.counts_unread.get(), "its × may discount it");
    rig.deleted(6, &[notif_photo("HEN", false)]);
    assert_eq!(lit(&rig), (1, 1));
    // An amber line and two clean results in one tick: one more, and the card is the amber line.
    rig.pass(9_000);
    rig.history.borrow_mut().push_delete(crate::support::DeleteRecord::for_test("D:/shoot", "IBX", 0, Vec::new(), 7, Vec::new()));
    rig.history.borrow_mut().push_delete(crate::support::DeleteRecord::for_test("D:/shoot", "JAY", 0, Vec::new(), 8, Vec::new()));
    rig.pending.borrow_mut().push(crate::operation_notices::delete_result_entry("Sent IBX", 0, "D:/shoot", true, 7, rig.now));
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::warn("KOI isn't in the bin", rig.now));
    rig.pending.borrow_mut().push(crate::operation_notices::delete_result_entry("Sent JAY", 0, "D:/shoot", true, 8, rig.now));
    rig.tick();
    assert_eq!(lit(&rig), (2, 2));
    assert_eq!(rig.app.get_toast_more(), 0, "and the clean ones aren't a +N behind it");
    assert_eq!(unread.get(), 2);
}

/// R48: Move rejected's result reaches the tick as its worker leaves it: the words, the severity it chose by
/// `OpSeverity::of_result` (the handler's own call is pinned in main.rs), folder kind 1, and the record the
/// move armed. `said` is what the sentence's clauses counted. The worker supplies the source folder.
fn r48_moved(rig: &NotifRig, seq: u64, photo: &str, fail: usize, said: usize) {
    rig.history.borrow_mut().push_move(crate::support::MoveRecord {
        tracking: Default::default(),
        folder: "D:/shoot".to_string(),
        pairs: vec![(format!("D:/shoot/{photo}.JPG").into(), format!("D:/shoot/Rejected/{photo}.JPG").into())],
        seq,
        steps: Vec::new(),
        subject: photo.to_string(),
    });
    rig.move_armed.set(Some(seq));
    let msg = format!("{}{}{}", crate::support::moved_to_rejected_text(1), crate::support::clause_skipped(said), crate::support::clause_failed(fail));
    *rig.slot.lock().unwrap() = Some((msg, crate::support::OpSeverity::of_result(fail, said), 1, Some("D:/shoot".to_string())));
    rig.tick();
}

/// R48: an Undo move from its press on: `press_undo_move` takes the record, its job runs on a disk that brings
/// back what it's told (`back`: `support::undo_moves`'s four counts, so nothing here touches a disk), and its
/// report folds as the tick's top does. The next tick puts it on the card.
fn r48_undone(rig: &NotifRig, seq: u64, back: (usize, usize, usize, usize)) {
    struct Back((usize, usize, usize, usize));
    impl crate::file_queue::FileIo for Back {
        fn barrier(&self, _: &std::path::Path) {}
        fn undo_moves(&self, _pairs: &[(std::path::PathBuf, std::path::PathBuf)], _tracking: &mut crate::support::MoveTracking,
            _lost: &mut std::collections::HashMap<std::path::PathBuf, String>) -> (usize, usize, usize, usize) {
            self.0
        }
    }
    let queue = crate::file_queue::FileQueue::with_runner(Box::new(move |job| crate::file_queue::run_job(job, &Back(back))));
    assert!(crate::file_queue::press_undo_move(&rig.history, &queue, seq, rig.now), "move {seq} is there to take back");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut done = Vec::new();
    while done.is_empty() {
        assert!(std::time::Instant::now() < deadline, "the undo's job reports");
        std::thread::sleep(std::time::Duration::from_millis(1));
        done = queue.take_results();
    }
    let to = crate::file_queue::FoldTo { history: &rig.history, pending: &rig.pending, landing_name: &rig.landing_name, reread: &rig.reread };
    for d in done {
        crate::file_queue::fold_file_done(d, &to, rig.now);
    }
    rig.tick();
}

/// R48 (owner, 11 November 2026: "2 B just make sure the notification is still there even though the bell
/// doesn't light up"). A clean Move rejected: its card as today, with its Undo and its 10 s, and its row in the
/// bell's list with its Undo. Only the bell stays unlit, and an × on its card has nothing to take off, so it
/// can't discount a red the bell still holds. Twice, on ANT then BEE.
///
/// FALSIFIER (L28): count a clean move for the bell (`lit` as `counted`): the first assert. `of_result` calls
/// nothing clean: the same. Set `toast_counts_unread` for a clean move: the × assert. Drop the row for a clean
/// move: the row assert.
#[test]
fn a_clean_move_rejected_shows_its_card_and_row_and_leaves_the_bell_unlit() {
    let rig = NotifRig::new("D:/shoot");
    let lit = |rig: &NotifRig| (rig.counters.0.get(), rig.app.get_notif_unread());
    let moved = crate::support::moved_to_rejected_text(1);
    for (seq, photo) in [(1, "ANT"), (2, "BEE")] {
        r48_moved(&rig, seq, photo, 0, 0);
        assert_eq!(lit(&rig), (0, 0), "{photo}: the bell stays unlit");
        assert!(!rig.counts_unread.get(), "{photo}: an × on its card takes nothing off");
        assert!(rig.app.get_toast_show(), "{photo}: its card shows");
        assert_eq!((rig.app.get_toast_text().to_string(), rig.app.get_toast_kind()), (moved.clone(), 1), "{photo}: in its own words, green");
        assert_eq!((rig.app.get_toast_seq(), rig.app.get_toast_undoable()), (seq as i32, true), "{photo}: with its Undo");
        assert_eq!(rig.counters.1.get(), crate::support::TOAST_MS_MAX, "{photo}: for as long as an Undo lingers");
        assert_eq!(rig.rows()[0].text.to_string(), moved, "{photo}: its row is in the list");
        assert!(rig.rows()[0].undoable && rig.rows()[0].seq == seq as i32, "{photo}: with its Undo");
    }
    assert_eq!(rig.rows().len(), 2, "one row each");

    // A red line lights the bell, and a clean move's card over it leaves that count alone.
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::error("Couldn't copy CAT", rig.now));
    rig.tick();
    assert_eq!(lit(&rig), (1, 1), "the red counts");
    r48_moved(&rig, 3, "DOG", 0, 0);
    assert_eq!(lit(&rig), (1, 1), "the move adds nothing");
    assert!(!rig.counts_unread.get(), "and its × can't take the red's count off");
}

/// R48: the same for a clean Undo move ("Brought back ANT"): its card shows, its row is in the list, and the
/// bell stays unlit. Move ANT, move BEE, Undo BEE, Undo ANT.
///
/// FALSIFIER (L28): count a clean move for the bell: the first assert. `run_undo_move` calls a clean undo
/// `Success` (leave out `Clean` from `of_result`'s answer): the same. Drop the undo's row: the row assert.
#[test]
fn a_clean_undo_move_shows_its_card_and_row_and_leaves_the_bell_unlit() {
    let rig = NotifRig::new("D:/shoot");
    let lit = |rig: &NotifRig| (rig.counters.0.get(), rig.app.get_notif_unread());
    r48_moved(&rig, 1, "ANT", 0, 0);
    r48_moved(&rig, 2, "BEE", 0, 0);
    for (seq, photo) in [(2, "BEE"), (1, "ANT")] {
        r48_undone(&rig, seq, (1, 0, 0, 0));
        let words = crate::platform::brought_back_text(photo);
        assert_eq!(lit(&rig), (0, 0), "{photo}: the bell stays unlit");
        assert!(!rig.counts_unread.get(), "{photo}: an × on its card takes nothing off");
        assert!(rig.app.get_toast_show(), "{photo}: its card shows");
        assert_eq!((rig.app.get_toast_text().to_string(), rig.app.get_toast_kind()), (words.clone(), 1), "{photo}: in the owner's words");
        assert_eq!(rig.rows()[0].text.to_string(), words, "{photo}: its row is in the list");
    }
    assert_eq!(rig.rows().len(), 4, "two moves and two undos, a row each");
}

/// R48: "One with something skipped or failed still lights it." Move rejected with a file skipped, then with
/// one failed; Undo move with a file skipped, with a side file left behind, and with one failed. Each lights the
/// bell by one, its card and row as today, and its × may take it off.
///
/// FALSIFIER (L28): `of_result` calls anything with no failure clean (`(0, _) => Clean`): the skipped rows. It
/// calls a failure clean: the failed rows. `run_undo_move` leaves `sk` or `side_not` out of what was said: their
/// rows. `step_notifs` leaves clean moves out of `counted` as well as `lit`: the "+N" row.
#[test]
fn a_move_or_its_undo_with_something_skipped_or_failed_lights_the_bell() {
    let rig = NotifRig::new("D:/shoot");
    let lit = || rig.counters.0.get();
    r48_moved(&rig, 1, "ANT", 0, 1);
    assert_eq!((lit(), rig.app.get_notif_unread()), (1, 1), "a move with a file skipped");
    assert!(rig.counts_unread.get() && rig.app.get_toast_undoable(), "its × may take it off, and its Undo is there");
    assert_eq!(rig.app.get_toast_kind(), 1, "green as today");
    r48_moved(&rig, 2, "BEE", 1, 0);
    assert_eq!((lit(), rig.app.get_toast_kind()), (2, 3), "a move with a file failed, red");
    r48_moved(&rig, 3, "CAT", 0, 0);
    r48_moved(&rig, 4, "DOG", 0, 0);
    r48_moved(&rig, 5, "EEL", 0, 0);
    assert_eq!(lit(), 2, "premise: three clean moves light nothing");
    r48_undone(&rig, 3, (0, 1, 0, 0));
    assert_eq!(lit(), 3, "an undo with a file skipped");
    assert!(rig.counts_unread.get());
    r48_undone(&rig, 4, (1, 0, 0, 1));
    assert_eq!(lit(), 4, "an undo with a side file left behind");
    r48_undone(&rig, 5, (0, 0, 1, 0));
    assert_eq!((lit(), rig.app.get_toast_kind()), (5, 3), "an undo with a file failed, red");
    assert_eq!(rig.rows().len(), 8, "every one has its row");

    // The "+N" is the card's own count of the cards it replaced, as today: a clean move's card replaced by
    // another's counts, though the bell doesn't.
    rig.pass(11_000);
    r48_moved(&rig, 6, "FOX", 0, 0);
    r48_moved(&rig, 7, "GNU", 0, 0);
    assert_eq!((lit(), rig.app.get_toast_more()), (5, 1), "GNU's card replaced FOX's: +1, and no light");
    *rig.slot.lock().unwrap() = Some(("Copied 1 file(s) to ./Picks".to_string(), crate::support::OpSeverity::from_err(false), 0, None));
    rig.tick();
    assert_eq!((lit(), rig.app.get_toast_more()), (6, 2), "the copy lights the bell, and the cards it replaced are its +2");
}

/// R48: "Copies, exports and every other row stay as they are." A finished copy, an export, and Empty ./Rejected
/// each light the bell by one, green, with an × that may take it off. Copy twice.
///
/// FALSIFIER (L28): count no success for the bell (`lit` filters `kind != 1`): every row. Mark every op result
/// clean in `op_result_notification`: the same.
#[test]
fn a_finished_copy_lights_the_bell_as_today() {
    let rig = NotifRig::new("D:/shoot");
    let op = |text: &str, kind: i32| {
        *rig.slot.lock().unwrap() = Some((text.to_string(), crate::support::OpSeverity::from_err(false), kind, None));
        rig.tick();
        (rig.counters.0.get(), rig.app.get_notif_unread(), rig.counts_unread.get(), rig.app.get_toast_kind())
    };
    assert_eq!(op("Copied 2 file(s) to ./Picks", 0), (1, 1, true, 1), "a copy");
    assert_eq!(op("Copied 3 file(s) to ./Picks", 0), (2, 2, true, 1), "another copy");
    assert_eq!(op("Exported 3 photos", 2), (3, 3, true, 1), "an export");
    assert_eq!(op(&crate::platform::empty_rejected_toast_text(4), -1), (4, 4, true, 1), "Empty ./Rejected, as today");
    assert_eq!(rig.rows().len(), 4);
}

/// R29: "The newest press's result raises it; an older clean result that a newer press has overtaken doesn't."
/// Del, Del at 0.2 s: the first's report arrives after the second press. The card names the newest either
/// way, and the older joins the list.
///
/// FALSIFIER (L28): `press_delete` doesn't note the newest press: the first row raises ANT. Compare with `<=`: nothing
/// raises at all. Take the first in a same-tick batch: the second block names the older.
#[test]
fn the_newest_press_names_the_card_on_a_double_press() {
    let rig = NotifRig::new("D:/shoot");
    let sent = crate::platform::sent_one_text;
    // Reports one tick apart.
    let (ant, bee) = (rig.press(1, &[notif_photo("ANT", false)]), rig.press(2, &[notif_photo("BEE", false)]));
    rig.report(ant);
    rig.tick();
    assert!(!rig.app.get_toast_show(), "ANT has been overtaken, so no card");
    assert_eq!(rig.rows().iter().map(|r| r.text.to_string()).collect::<Vec<_>>(), [sent("ANT")], "it joins the list");
    rig.report(bee);
    rig.tick();
    assert_eq!(rig.card(), (sent("BEE"), 2, true), "the newest press names the card");
    // Both in one tick, with a card from before: the newest again, and the older in the list.
    let (cat, dog) = (rig.press(3, &[notif_photo("CAT", false)]), rig.press(4, &[notif_photo("DOG", false)]));
    rig.report(cat);
    rig.report(dog);
    rig.tick();
    assert_eq!(rig.card(), (sent("DOG"), 4, true));
    // Commit 10 (R32): one run, in press order.
    assert_eq!(rig.rows().iter().map(|r| r.text.to_string()).collect::<Vec<_>>(), [crate::platform::sent_run_text(4)]);
    rig.toggle(0);
    assert_eq!(rig.lines(0).iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["DOG", "CAT", "BEE", "ANT"]);
    // Three, and the last two still going when the first reports: nothing yet, and the card stays on DOG.
    let (eel, fox, gnu) = (rig.press(5, &[notif_photo("EEL", false)]), rig.press(6, &[notif_photo("FOX", false)]), rig.press(7, &[notif_photo("GNU", false)]));
    rig.report(eel);
    rig.tick();
    assert_eq!(rig.card().0, sent("DOG"), "no card for EEL");
    rig.report(fox);
    rig.tick();
    assert_eq!(rig.card().0, sent("DOG"), "nor FOX");
    rig.report(gnu);
    rig.tick();
    assert_eq!(rig.card().0, sent("GNU"));
    // A delete a second after the last: it's the newest press, and it replaces the card.
    rig.pass(1_000);
    rig.deleted(8, &[notif_photo("HEN", false)]);
    assert_eq!(rig.card().0, sent("HEN"));
}

/// R29: a delete of a photo that isn't on screen always raises a card: the stage doesn't change, so "the next
/// photo appearing" isn't there to confirm it. Also in the middle of a run of deletes on the photo on screen.
/// The stage staying put is the landing rule's, pinned in Stage A.
///
/// FALSIFIER (L28): a run quiets the card: the second row. A clean delete raises only a card naming the photo on
/// screen: both.
#[test]
fn a_menu_delete_of_another_photo_raises_the_card() {
    let rig = NotifRig::new("D:/shoot");
    let sent = crate::platform::sent_one_text;
    rig.deleted(1, &[notif_photo("DOG", false)]);
    assert_eq!(rig.card(), (sent("DOG"), 1, true), "on its own");
    rig.deleted(2, &[notif_photo("ANT", false)]);
    rig.deleted(3, &[notif_photo("BEE", false)]);
    rig.deleted(4, &[notif_photo("EEL", true)]);
    assert_eq!(rig.card(), (sent(&crate::support::photo_subject(&notif_photo("EEL", true))), 4, true), "in the middle of a run");
    assert!(rig.app.get_toast_text().contains("[RAW+JPG]"), "and a pair says so");
}

/// R36: "A card whose seq was consumed clears at once." However it was taken: Ctrl+Z, a row's pill, the card's
/// own, or the bin check. A card about another act stays, so an older row's Recover can't wipe a red or a newer
/// delete's card. A transient card takes back no act, so it's never that card.
///
/// FALSIFIER (L28): the countdown doesn't ask `has_delete`: the second row. It asks about any card: the transient
/// row, or the older-row row. `write_toast_card` leaves the stamp: the transient row's seq.
#[test]
fn a_taken_seq_clears_its_card() {
    let rig = NotifRig::new("D:/shoot");
    rig.deleted(1, &[notif_photo("ANT", false)]);
    rig.deleted(2, &[notif_photo("BEE", false)]);
    // An older row's Recover: BEE's card stays.
    rig.history.borrow_mut().take_delete(1);
    rig.tick();
    assert_eq!(rig.card().1, 2);
    assert!(rig.app.get_toast_show(), "it's about BEE");
    // BEE's own, with no time gone.
    rig.history.borrow_mut().take_delete(2);
    rig.tick();
    assert!(!rig.app.get_toast_show(), "it clears at once");

    // A transient card has no act: it stays, and a stale stamp can't be read off it.
    let job = rig.press(3, &[notif_photo("CAT", false)]);
    rig.history.borrow_mut().hold_picture(3, "CAT", slint::Image::default());
    rig.report(job);
    rig.tick();
    assert!(rig.app.get_toast_picture_on(), "premise: all a delete's card has");
    crate::say_edit_result(&rig.app, &rig.counts_unread, &rig.counters.1, &rig.pending, "D:/shoot", "Still loading", 5_000, None);
    assert_eq!((rig.card().1, rig.app.get_toast_role(), rig.app.get_toast_picture_on()), (-1, 0, false), "it carries nothing of the delete's card");
    rig.history.borrow_mut().take_delete(3);
    rig.tick();
    assert!(rig.app.get_toast_show(), "it isn't about CAT");
    rig.pass(5_001);

    // A red with a Recover whose record goes: the same.
    rig.history.borrow_mut().push_delete(crate::support::DeleteRecord::for_test("D:/shoot", "DOG", 0, Vec::new(), 4, Vec::new()));
    rig.pending.borrow_mut().push(crate::operation_notices::delete_result_entry("Sent the RAW of DOG", 1, "D:/shoot", true, 4, rig.now));
    rig.tick();
    assert!(rig.app.get_toast_recover());
    rig.history.borrow_mut().take_delete(4);
    rig.tick();
    assert!(!rig.app.get_toast_show());
}

/// R29, R35: the card shows a small picture of the photo it names, from the strip's thumbnail at the press,
/// through the job's report. A blank tile if that wasn't loaded. A selection names no one photo and a problem
/// isn't about the picture, so they keep the dot. On the real window: the picture is 44 px, takes the dot's
/// place, and the widest row still fits the 320 px card, with a long name.
///
/// FALSIFIER (L28): `fold_file_done` drops the picture: the first row. It keeps it on a failure: the failure row.
/// It doesn't take it: `pictures` isn't empty. The tile mounts with no picture: the selection row's geometry.
/// The row keeps it out of its layout or a long name pushes the ×: the geometry rows.
#[test]
fn a_clean_deletes_card_shows_its_small_picture() {
    use i_slint_backend_testing::ElementHandle as E;
    let rig = NotifRig::new("D:/shoot");
    rig.app.set_motion_ui(false); // `toastcard.hot` snaps true, so the pills mount with no animation clock
    let tile = || E::find_by_element_id(&rig.app, "MainWindow::toastpicture").next();
    let thumb = || slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(6, 4));
    // A thumbnail, as the drain holds it at the press.
    let job = rig.press(1, &[notif_photo("ANT", true)]);
    rig.history.borrow_mut().hold_picture(1, "ANT", thumb());
    rig.report(job);
    rig.tick();
    assert!(rig.app.get_toast_picture_on(), "the picture is on the card");
    assert_eq!(rig.app.get_toast_picture().size().width, 6, "the very one");
    assert!(rig.history.borrow().pictures.is_empty(), "nothing holds it for the job any more");
    // Commit 10 (R35): the row's line keeps it, for as long as the line is listed, and the row hands it over.
    let line_picture = |rig: &NotifRig| rig.log.borrow()[0].fold.as_ref().map(|f| f.lines[0].picture.size().width);
    assert_eq!(line_picture(&rig), Some(6), "the line keeps it, for as long as it's listed");
    assert!(rig.log.borrow()[0].picture.is_none(), "and the row doesn't hold a second");
    hover(&rig.app, 100.0, 700.0); // a layout pass, off the card
    let card = E::find_by_element_id(&rig.app, "MainWindow::toastcard").next().expect("the card");
    let (cx, cw) = (card.absolute_position().x, card.size().width);
    let t = tile().expect("the tile is mounted");
    assert_eq!((t.size().width, t.size().height), (44.0, 44.0));
    assert_eq!(cw, 320.0);
    assert!((t.absolute_position().x - (cx + 12.0)).abs() < 0.01, "at the card's padding, in the dot's place");
    let cross = E::find_by_element_id(&rig.app, "MainWindow::tdisa").next().expect("the ×");
    assert!(cross.absolute_position().x + cross.size().width <= cx + cw - 12.0 + 0.01, "the row fits, with its Recover");
    // The widest words a real name makes: the row still fits, and the text takes what's left.
    let long = crate::platform::sent_one_text("20261103_152233_A7R05123_FINAL_EDIT [RAW+HEIC]");
    rig.app.set_toast_text(long.as_str().into());
    hover(&rig.app, 100.0, 700.0);
    let cross = E::find_by_element_id(&rig.app, "MainWindow::tdisa").next().expect("the ×");
    assert!(cross.absolute_position().x + cross.size().width <= cx + cw - 12.0 + 0.01, "a long name wraps: it pushes nothing off the card");
    let pill = E::find_by_element_type_name(&rig.app, "PillBtn").next().expect("Recover");
    assert!(pill.absolute_position().x + pill.size().width <= cross.absolute_position().x, "and Recover keeps its place");

    // With nothing loaded: a blank tile, no decode.
    let job = rig.press(2, &[notif_photo("BEE", false)]);
    rig.history.borrow_mut().hold_picture(2, "BEE", slint::Image::default());
    rig.report(job);
    rig.tick();
    assert!(rig.app.get_toast_picture_on() && rig.app.get_toast_picture().size().width == 0, "a blank tile");
    hover(&rig.app, 100.0, 700.0);
    assert!(tile().is_some());

    // A selection names no one photo.
    rig.deleted(3, &[notif_photo("CAT", false), notif_photo("DOG", false)]);
    assert!(!rig.app.get_toast_picture_on());
    hover(&rig.app, 100.0, 700.0);
    assert!(tile().is_none(), "no tile, and the dot is back");
    assert!(rig.log.borrow()[0].picture.is_none());
    assert_eq!(rig.log.borrow()[0].fold.as_ref().map(|f| f.lines.len()), Some(2), "its lines have theirs (commit 10)");

    // A failure isn't about the picture, and it doesn't keep it either.
    let job = rig.press(4, &[notif_photo("EEL", false)]);
    rig.history.borrow_mut().hold_picture(4, "EEL", thumb());
    struct BinRefuses;
    impl crate::file_queue::FileIo for BinRefuses {
        fn barrier(&self, _: &std::path::Path) {}
        fn list_files(&self, targets: &[crate::Shot]) -> Vec<std::path::PathBuf> {
            targets.iter().flat_map(|s| [s.raw.clone(), s.jpg.clone()]).flatten().collect()
        }
        fn recycle(&self, _paths: &[std::path::PathBuf]) -> crate::file_queue::Recycled {
            crate::file_queue::Recycled {
                files: Vec::new(), confirmed: true,
                #[cfg(target_os = "macos")]
                trash_paths: Vec::new(),
            }
        }
    }
    let done = crate::file_queue::run_job(job, &BinRefuses);
    let to = crate::file_queue::FoldTo { history: &rig.history, pending: &rig.pending, landing_name: &rig.landing_name, reread: &rig.reread };
    crate::file_queue::fold_file_done(done, &to, rig.now);
    rig.tick();
    assert_eq!(rig.app.get_toast_kind(), 3);
    assert!(!rig.app.get_toast_picture_on(), "the dot says it's red");
    assert!(rig.history.borrow().pictures.is_empty(), "and nothing keeps the picture");

    // The picture goes with the card's other things when a plain card takes over.
    rig.pass(9_000);
    let job = rig.press(5, &[notif_photo("FOX", false)]);
    rig.history.borrow_mut().hold_picture(5, "FOX", thumb());
    rig.report(job);
    rig.tick();
    assert!(rig.app.get_toast_picture_on());
    crate::show_transient_toast(&rig.app, &rig.counts_unread, &rig.counters.1, "Filename copied", 5_000);
    assert!(!rig.app.get_toast_picture_on());
    assert_eq!(rig.app.get_toast_picture().size().width, 0, "and it holds no thumbnail");
}

/// R36: "A clean Ctrl+Z raises no card when the photo lands on screen; a short card "Recovered {photo}" if the
/// person had moved." In Compare, "on screen" is either half: the owner was told a Recover that only returns
/// to the strip gets the short card. It pushes no row, lights no bell, and any Del clears it.
///
/// FALSIFIER (L28): `say_recovered` always speaks: the first row. It never does: the moved row. It reads the
/// photo on screen in Compare: the half row. It speaks over a red or behind the panel: their rows. It pushes a row: its
/// asserts. `clear_recovered_card` takes any card: the row after it.
#[test]
fn a_recovered_card_speaks_only_when_the_photo_isnt_on_screen() {
    let rig = NotifRig::new("D:/shoot");
    let words = "Recovered BEE [RAW+JPG]";
    let list = [notif_photo("ANT", false), notif_photo("BEE", true), notif_photo("CAT", false), notif_photo("DOG", false)];
    let named = || {
        let wait = crate::file_queue::Waited { seq: 1, pressed: rig.now, text: "Recovering BEE [RAW+JPG]…".to_string() };
        Some(crate::support::Named { files: [list[1].raw.clone(), list[1].jpg.clone()].into_iter().flatten().collect(), nav_at_press: 0, seats: Vec::new(), clean: Some(crate::support::CleanRecover { words: words.to_string(), wait }) })
    };
    let said = std::cell::RefCell::new(None);
    let over = |named, current, halves| crate::operation_notices::recover_over(&rig.app, named, (&list[..], current, halves), &said, &rig.log, &rig.model, rig.now, "D:/shoot", &rig.counters.1, &rig.counts_unread);
    let nothing_said = || {
        rig.tick();
        assert!(rig.rows().is_empty() && rig.pending.borrow().is_empty(), "no row, ever");
        assert_eq!(rig.counters.0.get(), 0, "and no bell");
    };

    // It landed on screen: the photo is the word.
    over(named(), 1, None);
    assert!(!rig.app.get_toast_show(), "nothing to say");
    nothing_said();
    // The person has moved on: it's only in the strip, so the card names it, briefly.
    over(named(), 3, None);
    assert_eq!(rig.app.get_toast_text().as_str(), words);
    assert_eq!((rig.counters.1.get(), rig.app.get_toast_kind(), rig.counts_unread.get()), (5_000, 0, false));
    nothing_said();
    assert_eq!(rig.app.get_toast_role(), crate::operation_notices::CARD_RECOVERED);
    // Any Del clears it, at the press, and a clean delete's card is no "+1" on it.
    crate::operation_notices::clear_recovered_card(&rig.app, &rig.counters.1);
    assert!(!rig.app.get_toast_show(), "gone at the press");
    over(named(), 3, None);
    rig.deleted(2, &[notif_photo("EEL", false)]);
    assert_eq!(rig.app.get_toast_more(), 0, "no +1");
    assert_eq!(rig.app.get_toast_role(), crate::operation_notices::CARD_CLEAN_DELETE);
    crate::operation_notices::clear_recovered_card(&rig.app, &rig.counters.1);
    assert!(rig.app.get_toast_show(), "and that clears only a Recovered card");
    rig.pass(3_001);
    rig.log.borrow_mut().clear();
    rig.rebuild();

    // Compare: in either half it's there to be seen. In neither, it went back to the strip.
    over(named(), 0, Some((1, 2)));
    assert!(!rig.app.get_toast_show(), "in half A");
    over(named(), 2, Some((0, 1)));
    assert!(!rig.app.get_toast_show(), "in half B, with the focus on A or B");
    over(named(), 0, Some((0, 2)));
    assert_eq!(rig.app.get_toast_text().as_str(), words, "in neither half");
    rig.pass(5_001);
    assert!(!rig.app.get_toast_show());

    // A partial said its piece in its row, and has nothing left to say here.
    let partial = named().map(|n| crate::support::Named { clean: None, ..n });
    over(partial, 3, None);
    assert!(!rig.app.get_toast_show());
    over(None, 3, None);
    assert!(!rig.app.get_toast_show(), "nor does a landing with no Recover");

    // The panel open: a card would be behind it, and no row is pushed. A red holds its seconds.
    rig.app.set_notif_open(true);
    over(named(), 3, None);
    assert!(!rig.app.get_toast_show());
    nothing_said();
    rig.app.set_notif_open(false);
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::error("a red line", rig.now));
    rig.tick();
    over(named(), 3, None);
    assert_eq!(rig.app.get_toast_text().as_str(), "a red line");
}

/// R17, R36: "Look at it here and make sure a person is never left wondering." A clean Recover says nothing at its
/// job's report, so the message it may have raised stays until the photo lands. On the card or as a row with
/// the panel open. Whichever way the wait falls, job or listing, it's the one from the press:
/// `file_queue`'s `a_clean_recovers_wait_lasts_until_the_landing`.
///
/// FALSIFIER (L28): `recover_over` doesn't retire: the card stays. It retires before a wait's own: its row.
#[test]
fn the_working_message_stays_until_the_photo_lands() {
    let rig = NotifRig::new("D:/shoot");
    let (toast_left, working) = (&rig.counters.1, "Recovering ANT…");
    let say = || crate::say_edit_result(&rig.app, &rig.counts_unread, toast_left, &rig.pending, "D:/shoot", working, 10_000, None);
    let list = [notif_photo("ANT", false), notif_photo("BEE", false)];
    let named = || {
        let wait = crate::file_queue::Waited { seq: 1, pressed: rig.now, text: working.to_string() };
        Some(crate::support::Named { files: list[0].jpg.clone().into_iter().collect(), nav_at_press: 0, seats: Vec::new(), clean: Some(crate::support::CleanRecover { words: "Recovered ANT".to_string(), wait }) })
    };
    let said = std::cell::RefCell::new(None);
    let over = |named, current| crate::operation_notices::recover_over(&rig.app, named, (&list[..], current, None), &said, &rig.log, &rig.model, rig.now, "D:/shoot", toast_left, &rig.counts_unread);

    // Said, and the photo lands on screen: it goes, and nothing else comes.
    say();
    *said.borrow_mut() = Some((1, working.to_string()));
    assert_eq!(rig.app.get_toast_text().as_str(), working);
    over(None, 0);
    assert!(rig.app.get_toast_show() && said.borrow().is_some(), "a landing that isn't its own leaves it");
    over(named(), 0);
    assert!(!rig.app.get_toast_show() && said.borrow().is_none(), "it goes with the landing");
    // The person moved on meanwhile: the short card takes its place, at once.
    say();
    *said.borrow_mut() = Some((1, working.to_string()));
    over(named(), 1);
    assert_eq!(rig.app.get_toast_text().as_str(), "Recovered ANT");
    assert!(said.borrow().is_none());
    rig.pass(5_001);
    // With the panel open it was a row, and the row goes: "no Recovering stands forever".
    rig.app.set_notif_open(true);
    say();
    *said.borrow_mut() = Some((1, working.to_string()));
    rig.tick();
    assert_eq!(rig.rows().iter().map(|r| r.text.to_string()).collect::<Vec<_>>(), [working]);
    over(named(), 0);
    assert!(rig.rows().is_empty());
    rig.app.set_notif_open(false);
}

// ── Delete round, commit 10: THE FOLD (R32 to R40). The real `step_notifs`, real presses, jobs and folds,
// and the real Recover presses (`NotifRig::recover`), on the real model. ──────────────────────────────────

/// R32: "the top row of the list: clean single deletes in this folder with a record join it." Stars and arrows
/// raise no row, so a run goes on through them, and time doesn't end it. A row of one is an ordinary row, with
/// Recover and no arrow. Two or more: "Sent 3 photos to the Recycle Bin", naming none of them (`seq` −1, so the
/// pinned row names Ctrl+Z's target), and the lines each name a photo, with its own Recover and stamp. The card
/// still names each delete (R29). Twice over (L53).
///
/// FALSIFIER (L28): `join_or_push` always pushes: the first row's count. It joins a row of any kind: the
/// selection row. `refold` keeps the run's `seq` at its newest: the row's stamp. It counts the joining line twice
/// or not at all: the heading. Lines lose their stamps or the newest isn't first: the lines.
#[test]
fn a_run_is_one_row_and_stars_do_not_split_it() {
    let rig = NotifRig::new("D:/shoot");
    let (sent, run) = (crate::platform::sent_one_text, crate::platform::sent_run_text);
    rig.deleted(1, &[notif_photo("ANT", false)]);
    assert_eq!(rig.folds(), [(sent("ANT"), 1, true, 1)], "a row of one is an ordinary row, with Recover and no arrow");
    // A star, an arrow, a moment: nothing raises a row, so nothing ends the run.
    crate::support::push_undo(&rig.undo, 2, rig.id(0), 3, 0);
    rig.pass(40_000);
    rig.deleted(3, &[notif_photo("BEE", true)]);
    assert_eq!(rig.card().0, sent("BEE [RAW+JPG]"), "the card names this delete");
    rig.deleted(4, &[notif_photo("CAT", false)]);
    assert_eq!(rig.folds(), [(run(3), -1, false, 3)], "one row, naming none of them");
    assert_eq!(rig.card(), (sent("CAT"), 4, true), "and the card names the newest, with its Recover");
    rig.toggle(0);
    assert_eq!(rig.lines(0), [
        ("CAT".to_string(), String::new(), 4, true, false),
        ("BEE".to_string(), "[RAW+JPG]".to_string(), 3, true, false),
        ("ANT".to_string(), String::new(), 1, true, false),
    ], "each photo, newest first, with its own way back");
    assert!(rig.rows()[0].open && rig.rows()[0].more == 0);
    // Again, after another row: a second run.
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::info("a background copy finished", rig.now));
    rig.tick();
    rig.deleted(5, &[notif_photo("DOG", false)]);
    crate::support::push_undo(&rig.undo, 6, rig.id(0), 2, 0);
    rig.deleted(7, &[notif_photo("EEL", false)]);
    assert_eq!(rig.folds()[0], (run(2), -1, false, 2));
    assert_eq!(rig.folds().len(), 3, "the run, the copy's row, the first run");
    assert_eq!(rig.folds()[2].3, 3, "which still holds its three");
    // A selection deleted together is its own row, and the next delete one at a time doesn't join it.
    rig.deleted(8, &[notif_photo("FOX", false), notif_photo("GNU", false)]);
    rig.deleted(9, &[notif_photo("HEN", false)]);
    assert_eq!(rig.folds()[..2], [(sent("HEN"), 9, true, 1), (crate::platform::sent_selected_text(2), 8, true, 2)]);
}

/// R32: "Any other row landing on top ends it." Move rejected's row, a red delete, a selection, a delete in another
/// folder: each is a row of its own, and the next clean delete starts a new run above it. Never a run further down.
///
/// FALSIFIER (L28): `join_or_push` finds a run anywhere in the list, not only on top: every row. It drops the folder
/// from the key: the other folder's row. A problem folds (`run_delete`'s seed): the red row and the partial selection.
#[test]
fn another_row_ends_a_run() {
    /// The bin refuses these photos' files, as when another program holds them open.
    struct Refuses(&'static [&'static str]);
    impl crate::file_queue::FileIo for Refuses {
        fn barrier(&self, _: &std::path::Path) {}
        fn list_files(&self, targets: &[crate::Shot]) -> Vec<std::path::PathBuf> {
            crate::file_queue::FileIo::list_files(&BinTakesAll, targets)
        }
        fn recycle(&self, paths: &[std::path::PathBuf]) -> crate::file_queue::Recycled {
            let taken: Vec<std::path::PathBuf> = paths.iter().filter(|p| !self.0.iter().any(|n| p.file_stem().is_some_and(|s| s == *n))).cloned().collect();
            crate::file_queue::FileIo::recycle(&BinTakesAll, &taken)
        }
    }
    let rig = NotifRig::new("D:/shoot");
    let refused = |seq: u64, photos: &[crate::Shot], names: &'static [&'static str]| {
        let done = crate::file_queue::run_job(rig.press(seq, photos), &Refuses(names));
        let to = crate::file_queue::FoldTo { history: &rig.history, pending: &rig.pending, landing_name: &rig.landing_name, reread: &rig.reread };
        crate::file_queue::fold_file_done(done, &to, rig.now);
        rig.tick();
    };
    let (sent, run) = (crate::platform::sent_one_text, crate::platform::sent_run_text);
    rig.deleted(1, &[notif_photo("ANT", false)]);
    rig.deleted(2, &[notif_photo("BEE", false)]);
    rig.history.borrow_mut().push_move(crate::support::MoveRecord { tracking: Default::default(), folder: "D:/shoot".to_string(), pairs: vec![("D:/shoot/CAT.JPG".into(), "D:/shoot/Rejected/CAT.JPG".into())], seq: 3, steps: Vec::new(), subject: "CAT".to_string() });
    rig.move_armed.set(Some(3));
    *rig.slot.lock().unwrap() = Some(("Moved CAT".to_string(), crate::support::OpSeverity::from_err(false), 1, Some("D:/shoot".to_string())));
    rig.tick();
    rig.deleted(4, &[notif_photo("DOG", false)]);
    rig.deleted(5, &[notif_photo("EEL", false)]);
    let red = "Couldn't delete FOX, another program may have it open. It's still in the folder.";
    refused(6, &[notif_photo("FOX", false)], &["FOX"]);
    rig.deleted(7, &[notif_photo("GNU", false)]);
    rig.deleted_on("E:/other", 8, &[notif_photo("HEN", false)], crate::support::DeleteRoute::Bin { asks: false });
    rig.deleted(9, &[notif_photo("IBX", false)]);
    assert_eq!(rig.folds(), [
        (sent("IBX"), 9, true, 1),
        (sent("HEN"), 8, false, 1), // its Recover is for its own folder
        (sent("GNU"), 7, true, 1),
        (red.to_string(), -1, false, 0),
        (run(2), -1, false, 2),
        ("Moved CAT".to_string(), 3, false, 0),
        (run(2), -1, false, 2),
    ], "each other row ends a run, and a delete in another folder is a row of that folder's");
    // The second time round: the run on top goes on.
    rig.deleted(10, &[notif_photo("JAY", false)]);
    assert_eq!(rig.folds()[0], (run(2), -1, false, 2));
    // Part of a selection stayed: its own row, red, with its Recover, and no fold. The next delete starts afresh.
    refused(11, &[notif_photo("KOI", false), notif_photo("LYN", false)], &["LYN"]);
    rig.deleted(12, &[notif_photo("MOA", false)]);
    assert_eq!(rig.folds()[..2], [(sent("MOA"), 12, true, 1), (format!("Sent 1 of 2 photos to the {}. 1 is still in the folder.", crate::platform::bin_noun()), 11, true, 0)]);
}

/// R33, R36: "Ctrl+Z: brings back the newest. 30 becomes 29 and its line leaves." At one the row reads by name, as
/// an ordinary row with Recover and no arrow (and no longer open), and at none it goes: the bell list is what's
/// still gone. Ctrl+Z reaches the newest line each time, and the job brings back that photo's files. Twice (L53).
///
/// FALSIFIER (L28): `taken_back` only retires the pill: the count. It leaves an empty row: the last row. It keeps
/// the fold open at one (`Fold::settle`): the open row. `line_rim` ignores a closed fold: the rim rows.
#[test]
fn ctrl_z_takes_the_newest_line_and_the_count_drops() {
    let rig = NotifRig::new("D:/shoot");
    let (sent, run) = (crate::platform::sent_one_text, crate::platform::sent_run_text);
    let arm = |rig: &NotifRig| crate::support::live_undo_arm(None, rig.history.borrow().delete_arm("D:/shoot"), "D:/shoot", None);
    for round in 0..2u64 {
        let s = round * 10;
        for (photo, seq) in [("ANT", s + 1), ("BEE", s + 2), ("CAT", s + 3)] {
            rig.deleted(seq, &[notif_photo(photo, false)]);
        }
        assert_eq!(rig.folds(), [(run(3), -1, false, 3)], "round {round}");
        rig.toggle(0);
        assert_eq!(crate::operation_notices::line_rim(&rig.log.borrow(), Some(s + 3), true), (s + 3) as i32, "round {round}: open, Undo's rim is on the newest line");
        // Ctrl+Z: what the arm names, the newest.
        assert_eq!(arm(&rig), Some(crate::support::UndoArm::Delete(s + 3)));
        assert!(rig.recover(s + 3));
        assert_eq!(rig.folds(), [(run(2), -1, false, 2)], "round {round}: 3 becomes 2");
        assert_eq!(rig.lines(0).iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["BEE", "ANT"], "round {round}: and its line has left");
        assert_eq!(crate::operation_notices::line_rim(&rig.log.borrow(), Some(s + 2), true), (s + 2) as i32, "round {round}: the rim moves on");
        assert_eq!(arm(&rig), Some(crate::support::UndoArm::Delete(s + 2)));
        assert!(rig.recover(s + 2));
        assert_eq!(rig.folds(), [(sent("ANT"), (s + 1) as i32, true, 1)], "round {round}: at one, an ordinary row by name");
        assert!(!rig.rows()[0].open, "round {round}: and no longer open");
        assert_eq!(crate::operation_notices::line_rim(&rig.log.borrow(), Some(s + 1), true), -1, "round {round}: the row has the rim now");
        assert!(rig.recover(s + 1));
        assert!(rig.folds().is_empty(), "round {round}: at none the row goes");
        assert_eq!(rig.recovered_files(), [["CAT.JPG"], ["BEE.JPG"], ["ANT.JPG"]], "round {round}: each press brought back its own");
    }
    // Closed, the rim has no line to sit on, and the pinned row names the target (by source, in the tick).
    rig.deleted(31, &[notif_photo("DOG", false)]);
    rig.deleted(32, &[notif_photo("EEL", true)]);
    assert_eq!(crate::operation_notices::line_rim(&rig.log.borrow(), Some(32), true), -1);
}

/// R33 (owner: "2 can use the foldable notification"): "lines each with their own Recover, plus a Recover for all
/// on the heading. ... Ctrl+Z brings back everything left in one press. The record holds per-photo file groups so a
/// line can restore one photo; the count drops; at one left it reads by name." A photo's side files go with it.
///
/// FALSIFIER (L28): `split_photo` takes the whole record, or no side file: the job's files. It leaves the photo in
/// the selection: Ctrl+Z's files. `line_recover_target` recovers the selection for a line: the first job. The
/// selection forgets it reads by name at one: the last rows. Steps don't split: BEE's star.
#[test]
fn a_selection_line_restores_one_photo_and_ctrl_z_the_rest() {
    struct WithSides;
    impl crate::file_queue::FileIo for WithSides {
        fn barrier(&self, _: &std::path::Path) {}
        fn list_files(&self, targets: &[crate::Shot]) -> Vec<std::path::PathBuf> {
            targets.iter().flat_map(|s| {
                let raw = s.raw.iter().flat_map(|r| [r.clone(), falcon_decode::sidecar_path_for(r, true)]);
                let jpg = s.jpg.iter().flat_map(|j| [j.clone(), falcon_decode::sidecar_path_for(j, false)]);
                raw.chain(jpg).collect::<Vec<_>>()
            }).collect()
        }
        fn recycle(&self, paths: &[std::path::PathBuf]) -> crate::file_queue::Recycled {
            crate::file_queue::FileIo::recycle(&BinTakesAll, paths)
        }
    }
    let rig = NotifRig::new("D:/shoot");
    let photos = [notif_photo("ANT", false), notif_photo("BEE", true), notif_photo("CAT", false)];
    // BEE had a star, deleted with the selection: its step goes with BEE.
    crate::support::push_undo(&rig.undo, 1, rig.id(1), 0, 0);
    let job = rig.press(2, &photos);
    // R35: each photo's picture, a different size for each, held in another order than the lines': by photo.
    for (photo, w) in [("CAT", 3), ("ANT", 1), ("BEE", 2)] {
        rig.history.borrow_mut().hold_picture(2, photo, slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, 1)));
    }
    let done = crate::file_queue::run_job(job, &WithSides);
    let to = crate::file_queue::FoldTo { history: &rig.history, pending: &rig.pending, landing_name: &rig.landing_name, reread: &rig.reread };
    crate::file_queue::fold_file_done(done, &to, rig.now);
    rig.tick();
    assert_eq!(rig.folds(), [(crate::platform::sent_selected_text(3), 2, true, 3)], "one row, with a Recover for all");
    let widths = |rig: &NotifRig| rig.log.borrow()[0].fold.as_ref().map(|f| f.lines.iter().map(|l| (l.name.clone(), l.picture.size().width)).collect::<Vec<_>>());
    assert_eq!(widths(&rig), Some(vec![("ANT".to_string(), 1), ("BEE".to_string(), 2), ("CAT".to_string(), 3)]), "each line its own picture");
    assert!(rig.log.borrow()[0].picture.is_none() && !rig.app.get_toast_picture_on(), "and the card names no one photo");
    rig.toggle(0);
    assert_eq!(rig.lines(0).iter().map(|l| (l.0.as_str(), l.1.as_str(), l.2, l.3)).collect::<Vec<_>>(), [("ANT", "", 2, true), ("BEE", "[RAW+JPG]", 2, true), ("CAT", "", 2, true)]);
    // BEE's line: BEE comes back, files and side files, and the selection keeps the other two.
    assert!(rig.recover_line(2, "BEE", 90));
    let bee = ["BEE.CR3", "BEE.xmp", "BEE.JPG", "BEE.JPG.xmp"];
    assert_eq!(rig.recovered_files(), [bee.map(String::from).to_vec()], "that one photo, with its side files");
    assert_eq!(rig.folds(), [(crate::platform::sent_selected_text(2), 2, true, 2)], "the count drops");
    assert_eq!(rig.lines(0).iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["ANT", "CAT"]);
    {
        let hist = rig.history.borrow();
        let record = hist.delete_by_seq(2).expect("the selection is still there");
        assert_eq!((record.photos, record.files().len()), (2, 4), "its two photos and their side files");
        assert!(record.steps.is_empty() && hist.on_the_way.iter().any(|(s, steps)| *s == 90 && steps.iter().any(|st| &*st.key.name == "BEE")), "BEE's star went with BEE");
    }
    // Ctrl+Z: what's left, in one press.
    assert_eq!(crate::support::live_undo_arm(None, rig.history.borrow().delete_arm("D:/shoot"), "D:/shoot", None), Some(crate::support::UndoArm::Delete(2)));
    assert!(rig.recover(2));
    assert_eq!(rig.recovered_files(), [["ANT.JPG", "ANT.JPG.xmp", "CAT.JPG", "CAT.JPG.xmp"].map(String::from).to_vec()]);
    assert!(rig.folds().is_empty(), "and the row has gone");

    // A selection of two: a line's Recover leaves one, by name, as an ordinary row. Then its line takes the rest.
    rig.deleted(3, &[notif_photo("DOG", false), notif_photo("EEL", true)]);
    rig.toggle(0);
    assert!(rig.recover_line(3, "DOG", 91));
    assert_eq!(rig.folds(), [(crate::platform::sent_one_text("EEL [RAW+JPG]"), 3, true, 1)], "at one left it reads by name");
    assert!(!rig.rows()[0].open);
    assert_eq!(rig.history.borrow().delete_by_seq(3).map(|r| (r.photos, r.shown_name())), Some((0, "EEL [RAW+JPG]".to_string())));
    assert!(rig.recover_line(3, "EEL", 92), "the last photo's own Recover is the selection's");
    assert_eq!(rig.recovered_files(), [vec!["DOG.JPG".to_string()], vec!["EEL.CR3".to_string(), "EEL.JPG".to_string()]]);
    assert!(rig.folds().is_empty() && !rig.history.borrow().has_delete(3));
    // A line for a photo the record doesn't hold takes nothing.
    rig.deleted(4, &[notif_photo("FOX", false), notif_photo("GNU", false)]);
    assert!(!rig.recover_line(4, "HEN", 93));
    assert!(rig.history.borrow().has_delete(4));
}

/// R37: "A recovered line with the panel open stays, dimmed, reading "Recovered", pill inert at the click, until the
/// panel closes, so the next line can't slide under the pointer. `run` drops it at once, so the count and `e.seq` are
/// right." A row of one the same. The panel's close, by any route, is what lets them go.
///
/// FALSIFIER (L28): `taken_back` ignores the panel: the lines go at once. The line stays live: its pill. The count
/// keeps it: the heading. `step_notifs` doesn't purge on a closed panel, or purges with it open: the close rows.
#[test]
fn a_recovered_line_stays_until_the_panel_closes() {
    let rig = NotifRig::new("D:/shoot");
    let (sent, run) = (crate::platform::sent_one_text, crate::platform::sent_run_text);
    for (photo, seq) in [("ANT", 1), ("BEE", 2), ("CAT", 3)] {
        rig.deleted(seq, &[notif_photo(photo, false)]);
    }
    rig.app.set_notif_open(true);
    rig.toggle(0);
    // BEE's line, in the middle.
    assert!(rig.recover(2));
    assert_eq!(rig.lines(0), [
        ("CAT".to_string(), String::new(), 3, true, false),
        ("BEE".to_string(), String::new(), 2, true, true),
        ("ANT".to_string(), String::new(), 1, true, false),
    ], "it stays where it was, dimmed, and CAT and ANT stay put");
    assert_eq!(rig.folds(), [(run(2), -1, false, 3)], "and the count is right");
    rig.tick();
    rig.pass(1_100);
    assert_eq!(rig.lines(0).len(), 3, "it stays while the panel is open");
    // CAT's too: one left, and the fold holds still.
    assert!(rig.recover(3));
    assert_eq!(rig.folds(), [(run(1), -1, false, 3)]);
    assert!(rig.rows()[0].open);
    // The panel closes: what came back goes, and ANT is an ordinary row again.
    rig.app.set_notif_open(false);
    rig.tick();
    assert_eq!(rig.folds(), [(sent("ANT"), 1, true, 1)]);
    assert!(!rig.rows()[0].open);
    // A row of one, the same: dimmed, reading "Recovered", with no pill, until the panel closes.
    rig.app.set_notif_open(true);
    rig.tick();
    assert!(rig.recover(1));
    let row = rig.rows()[0].clone();
    assert_eq!((row.text.to_string(), row.recover, row.recovered), (sent("ANT"), false, true));
    rig.pass(2_000);
    assert!(rig.rows()[0].recovered, "still there");
    rig.app.set_notif_open(false);
    rig.tick();
    assert!(rig.rows().is_empty(), "and gone once it closes");
}

/// R32: "The run key includes has-record, so "Deleted … for good" never joins "Sent …"." A card's or a stick's
/// deletes one at a time fold among themselves, with no Recover on their lines (R39: `Option` seq), and a photo only
/// in the cloud is a row of its own, as its dialog asked about it.
///
/// FALSIFIER (L28): drop `to_bin` from the key: the second row. Fold a cloud-only photo: the cloud row. Give a
/// for-good line a stamp: its lines.
#[test]
fn no_bin_rows_never_join_a_sent_run() {
    let rig = NotifRig::new("D:/shoot");
    let good = |photo: &str| crate::platform::deleted_one_text(crate::platform::GoneFrom::Drive, photo);
    let no_bin = || crate::support::DeleteRoute::NoBin;
    rig.deleted(1, &[notif_photo("ANT", false)]);
    rig.deleted_on("D:/shoot", 2, &[notif_photo("BEE", false)], no_bin());
    assert_eq!(rig.folds(), [(good("BEE"), -1, false, 1), (crate::platform::sent_one_text("ANT"), 1, true, 1)], "a for-good delete is no Sent");
    rig.deleted_on("D:/shoot", 3, &[notif_photo("CAT", true)], no_bin());
    assert_eq!(rig.folds()[0], (crate::platform::deleted_many_text(crate::platform::GoneFrom::Drive, 2), -1, false, 2), "the card's deletes fold among themselves");
    rig.toggle(0);
    assert_eq!(rig.lines(0), [("CAT".to_string(), "[RAW+JPG]".to_string(), -1, false, false), ("BEE".to_string(), String::new(), -1, false, false)], "with nothing to bring back");
    rig.deleted(4, &[notif_photo("DOG", false)]);
    assert_eq!(rig.folds()[0], (crate::platform::sent_one_text("DOG"), 4, true, 1), "and a Sent never joins them");
    // Only in the cloud: a row of its own, and the next delete starts afresh.
    rig.deleted_on("D:/shoot", 5, &[notif_photo("EEL", false)], crate::support::DeleteRoute::CloudOnly(vec!["EEL".to_string()]));
    rig.deleted_on("D:/shoot", 6, &[notif_photo("FOX", false)], crate::support::DeleteRoute::CloudOnly(vec!["FOX".to_string()]));
    assert_eq!(rig.folds().iter().take(2).map(|r| r.3).collect::<Vec<_>>(), [0, 0], "two rows, neither folds");
}

/// R34: "Open folds tracked by a stable run id (first line's seq), resolved inside the rebuild." A row above an open
/// fold going, or a row landing above it, leaves it open on its own lines, and the lines' own model is the same
/// one, changed in place, so a hovered Recover doesn't bounce. Several can be open, and `collapse_folds` closes them all.
///
/// FALSIFIER (L28): `toggle_fold` finds the first fold, not its id: the lower fold's row. `rebuild_notif_model` makes
/// the lines a new model: the identity row. `collapse_folds` misses one: the last row.
#[test]
fn open_fold_survives_a_row_above_it_going() {
    let rig = NotifRig::new("D:/shoot");
    rig.deleted(1, &[notif_photo("ANT", false)]);
    rig.deleted(2, &[notif_photo("BEE", false)]);
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::warn("a warning", rig.now));
    rig.tick();
    rig.deleted(3, &[notif_photo("CAT", false)]);
    rig.deleted(4, &[notif_photo("DOG", false)]);
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::info("a copy finished", rig.now));
    rig.tick();
    // The lower run, ANT and BEE, open.
    rig.toggle(3);
    let opened = |rig: &NotifRig| rig.rows().iter().map(|r| r.open).collect::<Vec<_>>();
    assert_eq!(opened(&rig), [false, false, false, true]);
    let lines = rig.rows()[3].lines.clone();
    // The row on top goes (×, as `on_notif_dismiss` does it), and a row lands above it.
    rig.log.borrow_mut().remove(0);
    rig.rebuild();
    assert_eq!(opened(&rig), [false, false, true], "it's still the open one");
    assert_eq!(rig.lines(2).iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["BEE", "ANT"], "on its own lines");
    rig.pending.borrow_mut().push(crate::tick::NotifEntry::info("another", rig.now));
    rig.tick();
    assert_eq!(opened(&rig), [false, false, false, true]);
    assert!(rig.rows()[3].lines == lines, "the same lines, changed in place");
    rig.pass(6_000);
    rig.rebuild();
    assert!(rig.rows()[3].lines == lines, "also when the times change");
    // The upper one too: both open.
    rig.toggle(1);
    assert_eq!(opened(&rig), [false, true, false, true]);
    crate::operation_notices::collapse_folds(&mut rig.log.borrow_mut());
    rig.rebuild();
    assert_eq!(opened(&rig), [false; 4], "all collapse");
    // R34: the newest 50 lines, then "Show 50 more", here 4.
    for seq in 5..59 {
        rig.deleted(seq, &[notif_photo(&format!("P{seq:02}"), false)]);
    }
    assert_eq!(rig.rows()[0].fold, 54, "one run of 54");
    rig.toggle(0);
    assert_eq!((rig.lines(0).len(), rig.rows()[0].more), (50, 4), "the newest 50, and 4 more to show");
    assert_eq!((rig.lines(0)[0].0.as_str(), rig.lines(0)[49].0.as_str()), ("P58", "P09"));
    assert!(crate::operation_notices::show_more_lines(&mut rig.log.borrow_mut(), rig.rows()[0].fold_id as u64));
    rig.rebuild();
    assert_eq!((rig.lines(0).len(), rig.rows()[0].more), (54, 0), "all of them");
    assert_eq!(rig.lines(0)[53].0, "P05");
}

/// R39: "`line.recover = e.dir == live_dir`, and one sentence inside a fold from another folder". A line there
/// offers nothing and its Recover takes nothing; coming back offers them again. A press from another folder says
/// so by name, in the fold's words.
///
/// FALSIFIER (L28): `sync_lines` ignores the folder: the lines. `away` is never set: the row. `line_recover_target`
/// takes it anyway: the press. The refusal keeps the old words: its pin.
#[test]
fn a_line_in_another_folder_offers_no_recover() {
    let rig = NotifRig::new("D:/shoot");
    rig.deleted(1, &[notif_photo("ANT", false)]);
    rig.deleted(2, &[notif_photo("BEE", false)]);
    rig.deleted(3, &[notif_photo("CAT", false), notif_photo("DOG", false)]);
    rig.toggle(0);
    rig.toggle(1);
    *rig.live_dir.borrow_mut() = "E:/other".to_string();
    rig.rebuild();
    for row in [0, 1] {
        assert!(rig.rows()[row].away, "row {row}: about another folder");
        assert!(rig.lines(row).iter().all(|l| !l.3), "row {row}: so its lines offer nothing");
    }
    assert!(!rig.rows()[0].recover, "nor the selection's own");
    assert!(!rig.recover_line(1, "ANT", 90) && !rig.recover_line(3, "CAT", 91), "and nothing is taken");
    assert!(rig.history.borrow().has_delete(1) && rig.history.borrow().has_delete(3));
    *rig.live_dir.borrow_mut() = "D:/shoot".to_string();
    rig.rebuild();
    assert!(!rig.rows()[1].away && rig.lines(1).iter().all(|l| l.3), "back in the folder, they offer it again");
    assert_eq!(crate::platform::cross_folder_recover_text("ANT", 0), "ANT is in another folder. Go back to it to bring it back.");
}

/// R38: the pinned row names Ctrl+Z's target when no row or open line has it, in its own grammar without
/// "Deleted": "Sent to the {bin} — {photo}".
///
/// FALSIFIER (L28): `pinned_sent_text` says "Deleted — {photo}" again.
#[test]
fn the_folds_handlers_are_wired() {
    assert_eq!(crate::platform::pinned_sent_text("EEL [RAW+JPG]"), format!("Sent to the {} — EEL [RAW+JPG]", crate::platform::bin_noun()));
}

/// R34, R35 on the real window: an open fold's lines sit under the heading's text column, each with its 32 px
/// picture, its name with the pair's label kept whole (only the name shortens), the time under it, and its own
/// Recover inside the card. The arrow is a 24 px box beside the ×, and the whole heading opens the fold, while its
/// × keeps its own click. The row's height takes the open lines.
///
/// FALSIFIER (L28): drop the tag's `min-width`: the long name's tag row. Lines lose their column: the x row. The
/// heading's hit target goes, or covers the ×: the click rows. The row's height leaves the lines out: the height row.
#[test]
fn an_open_folds_lines_fit_the_card() {
    use i_slint_backend_testing::ElementHandle as E;
    use i_slint_core::items::PointerEventButton::Left;
    let rig = NotifRig::new("D:/shoot");
    let long = "20261103_152233_A7R05123_FINAL_EDIT_SELECTS_V2";
    for (photo, seq, pair) in [("ANT", 1, false), (long, 2, true), ("CAT", 3, false)] {
        let job = rig.press(seq, &[notif_photo(photo, pair)]);
        rig.history.borrow_mut().hold_picture(seq, photo, slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(6, 4)));
        rig.report(job);
        rig.tick();
    }
    let model = std::rc::Rc::new(slint::VecModel::<ui::NotifRow>::default());
    let toggled = std::rc::Rc::new(std::cell::Cell::new(-1));
    let t = toggled.clone();
    rig.app.on_notif_fold(move |id| t.set(id));
    rig.app.set_can_recover(true);
    rig.app.set_notif_open(true);
    crate::operation_notices::rebuild_notif_model(&model, &rig.log.borrow(), rig.now, "D:/shoot");
    rig.app.set_notif_model(model.clone().into());
    hover(&rig.app, 100.0, 700.0);
    let one = |id: &str| E::find_by_element_id(&rig.app, id).next().unwrap_or_else(|| panic!("{id} is mounted"));
    let all = |id: &str| E::find_by_element_id(&rig.app, id).collect::<Vec<_>>();
    let row = one("MainWindow::nrow");
    let (rx, rw) = (row.absolute_position().x, row.size().width);
    let chevron = one("MainWindow::nfoldbox");
    assert_eq!((chevron.size().width, chevron.size().height), (24.0, 26.0), "the arrow's 24 px box, as tall as the ×");
    // A click on the heading's words opens it, by the fold's own id; the × keeps its own.
    let text = E::find_by_element_type_name(&rig.app, "Text").find(|t| t.accessible_label().is_some_and(|l| l == crate::platform::sent_run_text(3).as_str())).expect("the heading's words");
    click(&rig.app, text.absolute_position().x + 4.0, text.absolute_position().y + 4.0, Left);
    assert_eq!(toggled.get(), 1, "the heading opens its fold, by its first press's stamp");
    toggled.set(-1);
    let cross = one("MainWindow::ndxta");
    click(&rig.app, cross.absolute_position().x + 13.0, cross.absolute_position().y + 13.0, Left);
    assert_eq!(toggled.get(), -1, "the × isn't the arrow");
    // Open, as the handler does it.
    assert!(crate::operation_notices::toggle_fold(&mut rig.log.borrow_mut(), 1));
    crate::operation_notices::rebuild_notif_model(&model, &rig.log.borrow(), rig.now, "D:/shoot");
    hover(&rig.app, 100.0, 700.0);
    let lines = all("MainWindow::nline");
    assert_eq!(lines.len(), 3, "a line for each");
    let pics = all("MainWindow::nlpic");
    let column = rx + 12.0 + 8.0 + 8.0;
    for (pic, line) in pics.iter().zip(&lines) {
        assert_eq!((pic.size().width, pic.size().height), (32.0, 32.0), "the small picture");
        assert!((line.absolute_position().x - column).abs() < 0.01, "under the heading's words");
        assert!(line.absolute_position().x + line.size().width <= rx + rw - 12.0 + 0.01, "inside the card");
    }
    let tag = one("MainWindow::nltag");
    let titles = all("MainWindow::nltitle");
    let pill = all("MainWindow::nlrecover");
    assert_eq!(pill.len(), 3, "each with its own Recover");
    assert!(tag.absolute_position().x + tag.size().width <= pill[1].absolute_position().x, "the pair's label stays whole, before Recover");
    let title = &titles[1];
    assert!(title.size().width > 20.0 && title.size().width < 200.0, "only the name shortens: {}", title.size().width);
    assert!(title.absolute_position().x + title.size().width <= tag.absolute_position().x + 0.01, "and it doesn't run into the label");
    // The lines sit under the heading, and the card takes them in.
    let (head, host, card) = (one("MainWindow::nrow"), one("MainWindow::nlines"), one("MainWindow::nrowcard"));
    assert!((host.absolute_position().y - (head.absolute_position().y + head.size().height)).abs() < 0.01, "under the heading");
    let last = lines.last().expect("a line");
    let card_bottom = card.absolute_position().y + card.size().height;
    assert!(last.absolute_position().y + last.size().height + 12.0 <= card_bottom + 0.01, "the card's height takes the lines, and its inset under them");
    assert!((host.absolute_position().y + host.size().height - card_bottom).abs() < 0.01);
}

// ───────────────────────────────────────────────────────────────────────────────────
// v0.8.121 — ROUND B, FIX WAVE (the v0.8.119+v0.8.120 adversarial audit's rulings).
// ───────────────────────────────────────────────────────────────────────────────────

/// v0.8.121 (Round-B fix F23a = audit A15): the delete result's ENTRY SHAPE, as the pure fn
/// `on_delete_recycle` actually calls. The events-centre test used to hand-build its own
/// `NotifEntry`, so the falsifier it NAMED ("drop `.with_recover()` from the delete push") could
/// never fire — the same L28 hole `custom_icc_boot_apply` was extracted to close.
///
/// FALSIFIER (L28): drop the `if can_recover` arm and row 1 reddens; change the kind expression to
/// a constant and row 2 or 3 reddens; drop `.in_dir(dir)` and row 4 reddens; re-couple the two —
/// `if can_recover && fail == 0` — and row 3b reddens, which is the v0.8.130 behaviour.
#[test]
fn a_delete_result_offers_recovery_only_when_a_recovery_exists() {
    use std::time::Instant;
    let now = Instant::now();

    // Row 1+2: a CLEAN recycle — success severity, and the Recover pill.
    let ok = crate::operation_notices::delete_result_entry("Sent 2 file(s) to the Recycle Bin", 0, "D:/shoot", true, 7, now);
    assert!(ok.recover, "a clean recycle recorded a recovery, so it offers one");
    assert_eq!(ok.kind, 1, "…as a success, the op-result convention every sibling uses");

    // Row 3: a TOTAL failure — error severity, and no offer: nothing reached the bin.
    let bad = crate::operation_notices::delete_result_entry("Delete did not complete — locked", 1, "D:/shoot", false, 7, now);
    assert!(!bad.recover, "nothing reached the bin, so there is nothing to recover");
    assert_eq!(bad.kind, 3, "…and it reads as an error");

    // Row 3b (v0.8.131, F-P11 rule 6): SEVERITY AND OFFER ARE INDEPENDENT. A partial recycle is an
    // error AND offers Recover — the caller re-stats the batch, so it knows exactly which files
    // left. Before the reconciliation this pair was impossible to produce and the doctrine comment
    // said it should be; that was a claim about what the app could see, not about what is true.
    let partial = crate::operation_notices::delete_result_entry("Sent 2 of 3 file(s) to the Recycle Bin — 1 did not go", 1, "D:/shoot", true, 7, now);
    assert_eq!(partial.kind, 3, "a partial delete still reads as an error");
    assert!(partial.recover, "…and still offers back the files that DID go");

    // Row 4: every entry is tagged with the folder it ran in (the O6 identity rule's input).
    assert_eq!(ok.dir, "D:/shoot");
    assert_eq!(bad.dir, "D:/shoot");

    // Row 5 (v0.8.186, U3): the ACT STAMP rides the entry on exactly the rows that describe a live
    // reversal, because that is what the undo rim points at. The offer and the stamp are the same
    // question asked once — a row with no recovery has no act to rim.
    // FALSIFIER: move `with_seq` outside the `if can_recover` arm and the `bad` row reddens; drop
    // it entirely and the `ok` row does.
    assert_eq!(ok.seq, Some(7), "a recoverable delete is an undoable act, and the row says which");
    // Row 6 (R29, R30): nothing failed is a clean delete, of that press, and anything else isn't.
    assert_eq!((ok.clean_delete(), bad.clean_delete(), partial.clean_delete()), (Some(7), None, None));
    let for_good = crate::operation_notices::delete_result_entry("Deleted IMG for good", 0, "D:/shoot", false, 8, now);
    assert_eq!((for_good.clean_delete(), for_good.seq), (Some(8), None), "a delete with no way back is clean, and has no act to rim");
    assert_eq!(partial.seq, Some(7), "…a partial one too: its Recover pill is live");
    assert_eq!(bad.seq, None, "nothing reached the bin ⇒ no act ⇒ nothing for a rim to point at");
}

/// v0.8.130 (W2-2, owner ruling Q1 + spec 2.2 / ledger L5): THE ASK-FIRST [Yes][No] PAIR SITS ON
/// ITS OWN ROW, INSIDE THE CARD.
///
/// The toast card is a hard 320px with no clip, and the v0.8.105 arithmetic already proved that ONE
/// inline pill pushes the row to 372-410px. So a Yes/No pair had to take the second-row precedent
/// the "Open Settings" pill established — and this row is the measurement, not the comment.
///
/// FALSIFIER (L28): move the two pills into `toastrow` (the inline row) and the y-ordering assert
/// reddens because they would share the sentence's row; widen either label until the pair exceeds
/// the card and the right-edge assert reddens.
#[test]
fn the_ask_first_pair_rides_its_own_toast_row() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    // motion OFF makes `eff-reveal` snap to 1.0, which is what `toastcard.hot` gates the action
    // pills on -- the rig runs no animation clock, so without this every pill is unmounted.
    app.set_motion_ui(false);
    app.set_toast_text("Rate all 12 photos 3★?".into());
    app.set_toast_show(true);
    app.set_toast_bulk_ask(true);
    hover(&app, 600.0, 400.0);
    i_slint_core::properties::ChangeTracker::run_change_handlers();
    let pill = |label: &str| {
        i_slint_backend_testing::ElementHandle::find_by_accessible_label(&app, label)
            .next()
            .unwrap_or_else(|| panic!("the '{label}' pill is mounted while the ask is armed"))
    };
    let yes = pill("Yes");
    let no = pill("No");
    let sentence = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::toastrow")
        .next()
        .expect("the toast's sentence row");
    assert!(
        yes.absolute_position().y >= sentence.absolute_position().y + sentence.size().height - 1.0,
        "the pair is BELOW the sentence row, not inline with it (sentence bottom {}, Yes at {})",
        sentence.absolute_position().y + sentence.size().height,
        yes.absolute_position().y
    );
    assert!(
        (yes.absolute_position().y - no.absolute_position().y).abs() < 0.5,
        "…and the two pills share that row"
    );
    let card_right = sentence.absolute_position().x + sentence.size().width;
    assert!(
        no.absolute_position().x + no.size().width <= card_right + 0.5,
        "the pair fits inside the 320px card (No ends at {}, card row ends at {card_right})",
        no.absolute_position().x + no.size().width
    );
    assert!(no.absolute_position().x > yes.absolute_position().x, "Yes first, then No — reading order");
    app.set_toast_bulk_ask(false);
    app.set_toast_show(false);
}

/// v0.8.131 (F-P1 rule 4 + F-P5 rule 3) — THE ASK'S ONE TRANSACTION AND ITS ONE TEARDOWN.
///
/// Two properties of the ask-first bulk rating that only the real window can answer:
///
/// (a) The [Yes] pill fires EXACTLY ONE callback. v0.8.130 shipped `bulk-rate-yes();
///     dismiss-toast();`, and the moment the handler started raising a counted result on that same
///     card (F-P1) the dismissal killed the sentence in the same event — the user pressed Yes and
///     saw nothing. Swapping the two would have been worse still: `dismiss-toast` is one of F-P5's
///     teardown sites now, so it clears the arming flag and the captured subject that
///     `bulk-rate-yes` gates on, and [Yes] would have become a no-op. So the pill calls one thing
///     and the handler owns the whole transaction.
///
/// (b) The teardown is DIFFERENTIAL: it clears the arming flag AND the captured subject. v0.8.130
///     cleared only the flag, leaving a live target vector behind every dismissal, and its comment
///     claimed a coverage it did not have (ledger L18).
///
/// FALSIFIER (L28): restore `root.dismiss-toast()` beside `root.bulk-rate-yes()` in the pill and
/// the "one callback" assert reddens; make `support::clear_bulk_ask` clear only the flag (the
/// v0.8.130 body) and the subject assert reddens.
#[test]
fn the_yes_pill_is_one_transaction_and_the_teardown_takes_the_subject_with_it() {
    let app = boot();
    // motion OFF makes `toastcard.hot` snap true with no event loop to advance the reveal
    // animation — the documented dev-toggle path, not a rig-only shortcut.
    app.set_motion_ui(false);
    app.set_toast_show(true);
    app.set_toast_text("Rate all 3 photos 5★?".into());
    let ask = crate::support::BulkAsk {
        stars: 5,
        targets: vec![1, 2, 3],
        select_gen: 4,
        generation: 1,
        dir: "D:/A".into(),
        via: crate::support::BulkArmSource::Keys,
    };
    crate::support::arm_bulk_ask(&app, ask.clone());
    assert!(app.get_toast_bulk_ask(), "the pair is armed");
    assert_eq!(crate::support::peek_bulk_ask().as_ref(), Some(&ask), "…and the subject is captured");

    let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::<&'static str>::new()));
    {
        let c = calls.clone();
        app.on_bulk_rate_yes(move || c.borrow_mut().push("yes"));
    }
    {
        let c = calls.clone();
        app.on_dismiss_toast(move || c.borrow_mut().push("dismiss"));
    }
    let pills: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&app, "PillBtn")
        .map(|p| (p.absolute_position(), p.size()))
        .collect();
    assert_eq!(pills.len(), 2, "the ask mounts exactly [Yes][No] — nothing else is armed here");
    let (p, s) = pills.iter().min_by(|a, b| a.0.x.partial_cmp(&b.0.x).unwrap()).copied().unwrap();
    click(&app, p.x + s.width / 2.0, p.y + s.height / 2.0, i_slint_core::items::PointerEventButton::Left);
    assert_eq!(
        calls.borrow().as_slice(),
        ["yes"],
        "the pill fires the handler and NOTHING else — the dismissal is the handler's own first act"
    );

    // (b) the teardown, on the path the × takes.
    assert!(
        crate::support::clear_bulk_ask(&app).is_some(),
        "the teardown hands back the capture it took (v1.0.0-rc item 30, §1.C)"
    );
    assert!(!app.get_toast_bulk_ask(), "the arming flag is down");
    assert_eq!(crate::support::peek_bulk_ask(), None, "…and so is the subject it armed");
    assert_eq!(crate::support::take_bulk_ask(), None, "a torn-down ask cannot be answered later");
}

/// v0.8.186 (U2 / F-C) — **the Events header fits its panel in its WIDEST state** (ledger L5).
/// This row is the round’s L5 gate, and it is now on its THIRD composition.
///
/// The header is a `HorizontalLayout` of HUGGING pills plus a 1px divider and the 28px dismiss X,
/// with exactly one stretchy cell: the "Events" title. A `Text` at the default `overflow: clip` /
/// `wrap: no-wrap` reports `min == preferred` (i-slint-core `text_layout_info`), so the title
/// CANNOT absorb a deficit by shrinking — a row that no longer fits pushes the X straight past the
/// panel’s right edge and it clips SILENTLY, which is exactly how v0.8.77’s Save button was lost.
///
/// THE HISTORY, because this budget has been the round-shaping number twice. v0.8.184 mounted SIX
/// cells (title · Undo · Redo · Undo move · Clear · X) and measured **327 of 320** at the header’s
/// inherited `Theme.space-2`; the ruling spent the 7px overflow on gap (`Theme.space-1h`, 8 → 6px,
/// × 5 gaps = −10px) and shipped **317 of 320, 3px of slack**.
///
/// v0.8.186 collapses the pair the owner asked to unify: the separate "Undo move" pill RETIRES and
/// its verb becomes a STATE of the Undo pill (`cull-undo-label`). That gives back a whole cell, so
/// the 6px instance override is DELETED and the header runs at the inherited 8px again — and the
/// slack it buys is what pays for the divider the owner ruled in ("as now there should be
/// sufficient space for it").
///
/// THE WIDEST STATE IS NO LONGER A MOUNT, IT IS A LABEL, and that is the substantive change to what
/// this test guards: no `if`-gated cell is left in the row, so the widest state is the Undo pill
/// rendering its longest label. The test drives `cull-undo-label` to "Undo move" — the wider of the
/// two strings `support::undo_pill_label` can ever return — and measures there. Both states are
/// printed, and the SUM is asserted against the real 320px body.
///
/// THE SHIPPED MEASUREMENT (this run):
///
///   title 50 + Undo move 76 + Redo 44 + divider 1 + Clear 44 + X 28 + 5 gaps × 8 = **283** of 320
///     → **37px of slack**, against v0.8.184's three.
///
/// The divider costs 9 of the 34px the collapse returned — its own 1px cell plus the gap it adds —
/// and the narrow state ("Undo") measures Undo 45, i.e. the label swing is 31px, all of it absorbed
/// by the title's residual (87 → 118).
///
/// FALSIFIER (L28) — the exact edits that redden this row:
///   • restore the `spacing: Theme.space-1h` override and the GAP assert fails (it reads the gap
///     off the shipped geometry, between two adjacent hugging cells);
///   • re-mount a separate "Undo move" pill and the `evundomove` absence assert fails;
///   • delete the divider, or move it out of the Redo|Clear seam, and its own asserts fail;
///   • unbind `text: root.cull-undo-label` (back to a literal "Undo") and the DIFFERENTIAL fails —
///     the Undo cell would stop growing with the label, which is the whole mechanism the collapse
///     rests on;
///   • grow any label past the measured slack, or add a cell, and the SUM assert fails before
///     anything can clip, which is the point of pinning the sum rather than only the overflow.
///
/// WHAT IS *NOT* GUARDED HERE, STATED PLAINLY (carried forward from v0.8.184’s verify, still true).
/// `TITLE_NATURAL`, and the two `20.0`s that re-type `Theme.space-5`, are constants rather than
/// measured cells. A guard on the title constant was written and then deleted for being the sum
/// assert restated — the title is the row's only stretch-1 cell, so `tw == 320 - controls` whenever
/// the row fits, and any comparison against `tw` collapses into `controls <= 270`. No independent
/// stale-high guard is expressible from this tree: while the row fits, the residual hides the
/// natural width; once it over-subscribes the residual is gone, but the two live guards have
/// already fired. Those two — the SUM against the body, and the `right <= inner_right` detector
/// reading both edges from the live geometry — are the guards. A stale constant would only ever
/// under-report the SLACK, never hide an overflow.
#[test]
fn the_events_header_fits_its_panel_in_its_widest_state() {
    // The MEASURED natural width of the title "Events" at `Theme.title-size` 15px / weight 600,
    // taken from the v0.8.184 run where the row over-subscribed and the stretchy title therefore
    // rendered at its own minimum. It is the one cell whose rendered width cannot be read while
    // the row has surplus (it absorbs all of it), so it is stated rather than measured here.
    const TITLE_NATURAL: f32 = 50.0;
    const GAP: f32 = 8.0; // Theme.space-2 — the INHERITED gap, restored by the U2 collapse
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    app.set_motion_ui(false);
    app.set_notif_open(true);
    // THE WIDEST STATE: the Undo pill wearing the longer of its two labels. `can-undo-move` is set
    // too, but only so the absence assert below runs in the exact state that used to mount a pill.
    app.set_can_undo_move(true);
    app.set_cull_undo_label("Undo move".into());

    let one = |id: &str| {
        let v: Vec<_> =
            i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id).collect();
        assert_eq!(v.len(), 1, "exactly one {id} is mounted with only the events panel open");
        (v[0].absolute_position().x, v[0].size().width)
    };
    hover(&app, 600.0, 300.0);

    // THE RETIREMENT (U2): the separate pill is GONE from the element tree — not hidden, not
    // disabled — in the very state that used to mount it.
    assert_eq!(
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::evundomove")
            .count(),
        0,
        "the separate Undo-move pill is retired: one button, one chord, a state-derived label"
    );

    let (px, pw) = one("MainWindow::evpanel");
    let inner_left = px + 20.0; // Theme.space-5, the panel column's own padding
    let inner_right = px + pw - 20.0;
    assert_eq!(inner_right - inner_left, 320.0, "the events body is the 320px inner row");

    let (ux, uw) = one("MainWindow::evundo");
    let (rx, rw) = one("MainWindow::evredo");
    let (dx, dw) = one("MainWindow::evdiv");
    let (cx, cw) = one("MainWindow::evclear");
    // The header's ×: the dismiss button of a title row in the events panel's top 64 px (the develop and the info panel's
    // title rows are `PanelHeader`s with a dismiss button too; the info panel's lies under the events panel's corner).
    let ev = {
        let e = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::evpanel").next().expect("the events panel");
        (e.absolute_position(), e.size())
    };
    let in_ev = |e: &i_slint_backend_testing::ElementHandle| {
        let (p, z) = (e.absolute_position(), e.size());
        p.x >= ev.0.x && p.y >= ev.0.y && p.x + z.width <= ev.0.x + ev.1.width && p.y + z.height <= ev.0.y + 64.0
    };
    let close: Vec<_> = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "PanelHeader::phclose").filter(in_ev).collect();
    assert_eq!(close.len(), 1, "exactly one × in the events panel's header");
    let (xx, xw) = (close[0].absolute_position().x, close[0].size().width);
    let (tx, tw) = one("PanelHeader::phtitle");

    // The row's order, left to right: the REVERSAL family, then the rule, then the destructive
    // Clear, then the dismiss X. The divider's POSITION is the owner's ruling (D19), so the seam it
    // sits in is pinned here and not merely its existence.
    assert!(tx < ux && ux < rx, "title, then Undo, then Redo");
    assert!(rx < dx && dx < cx && cx < xx, "…then the divider, Clear and the dismiss X");
    assert_eq!(dw, 1.0, "the divider is the app's 1px rule weight, like every other Theme.divider");
    // v0.8.186 (fix wave, hunter finding 7): PIN DEVIATION 3's OWN ARITHMETIC. The height is 20
    // rather than the sketched ~18 for an L41 reason — the row is 28px, so h = 18 centres at
    // y = 5 → device 7.5 at 150%, a bar straddling a pixel row at both ends; only h ≡ 0 (mod 4)
    // keeps the origin even, and 20 → y = 4 → device 6 / 30. That reasoning is only true while BOTH
    // numbers hold, so both are read off the shipped geometry here.
    let (dy, dh) = {
        let e = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::evdiv")
            .next()
            .expect("the divider is mounted");
        (e.absolute_position().y, e.size().height)
    };
    assert_eq!(dh, 20.0, "the divider is 20px — the even-y neighbour of the sketched 18 (L41)");
    // …and it is CENTRED, which is the half that a dropped `y:` binding would silently lose: the
    // rule would top-align against the 28px row and read as a tick mark beside the pills.
    let (xy, xh) = {
        let e = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "PanelHeader::phclose")
            .find(in_ev)
            .expect("the dismiss X is mounted");
        (e.absolute_position().y, e.size().height)
    };
    assert!(
        ((dy + dh / 2.0) - (xy + xh / 2.0)).abs() < 0.01,
        "the divider is vertically centred in the header row (rule centre {}, row centre {}) — \
         drop its `y:` binding and it top-aligns",
        dy + dh / 2.0,
        xy + xh / 2.0
    );
    assert_eq!((28.0 - dh) / 2.0, 4.0, "…and the centring arithmetic itself is the even (28−20)/2");

    // THE RESTORED SPACING, read off the shipped geometry rather than trusted: the gap between two
    // adjacent hugging cells IS this instance's `spacing`, and a re-added override shows up here
    // first, with a sentence that names the cause.
    assert!(
        ((ux + uw + GAP) - rx).abs() < 0.01,
        "the header runs at the INHERITED Theme.space-2 {GAP}px (Undo ends {}, Redo starts {rx}) — \
         the v0.8.184 6px override is retired with the cell it was paying for",
        ux + uw
    );

    let controls = uw + rw + dw + cw + xw + 5.0 * GAP; // six cells, five gaps
    let widest = controls + TITLE_NATURAL;
    let slack = 320.0 - widest;
    let right = xx + xw;
    println!(
        "F-C widest header: title {TITLE_NATURAL} (residual {tw}) | Undo move {uw} | Redo {rw} | \
         divider {dw} | Clear {cw} | X {xw} | 5 gaps {} | SUM {widest} of 320 — slack {slack}px \
         | row right {right} vs budget {inner_right}",
        5.0 * GAP
    );
    // THE L5 ASSERT the round exists for — the summed WIDEST state against the real body.
    assert!(
        widest <= 320.0,
        "the header's widest state sums to {widest}px in a 320px body (slack {slack}px) — a \
         hugging pill row neither shrinks nor wraps, it clips (L5)"
    );
    // …and the direct overflow detector, which is what a deficit actually looks like on screen.
    assert!(
        right <= inner_right + 0.01,
        "the header overflows its 320px body: the dismiss X ends at {right}, the panel body at \
         {inner_right}"
    );

    // DIFFERENTIAL (the L28 sub-clause): the widest state is a LABEL now, so the thing to prove is
    // that the label really drives the cell. Narrow it and the Undo pill must shrink, with the
    // title's residual absorbing every pixel it gives back — which also proves the row is really
    // being measured rather than satisfied by a layout that ignores its children.
    app.set_cull_undo_label("Undo".into());
    hover(&app, 600.0, 300.0);
    let (_, uw2) = one("MainWindow::evundo");
    let (_, tw2) = one("PanelHeader::phtitle");
    assert!(uw2 < uw, "the shorter label makes a narrower pill ({uw2} vs {uw})");
    assert_eq!(
        tw2 - tw,
        uw - uw2,
        "every pixel the label gives back goes to the title's residual — the pill hugs its own text"
    );
    println!("F-C narrow header: Undo {uw2} (was {uw}) | title residual {tw2} (was {tw})");
    app.set_notif_open(false);
}

/// v0.8.186 (U4 / F-E) — **the pinned last-action row mounts on its property, and YIELDS.**
///
/// The owner's ask was for a row describing the last action "for things that does not trigger a
/// notification - like flagged HWU_1234", with "a blue circle indicator before the start of the
/// sentence to indicate it is the one to be undone". The row is deliberately NOT a model entry: it
/// lives above `notifflick` in the panel column, driven by one string property, so it cannot be
/// cleared, counted, dismissed or persisted — four behaviours that would each have needed their own
/// exclusion had it been an event.
///
/// WHAT THIS ROW PROVES, and it is the mount CONTRACT and the GEOMETRY rather than the sentence:
/// the row is an `if`-gate on `last-act-text` (L4 — a false gate contributes NO child, never an
/// invisible one), it sits ABOVE the scrolling list, it does not disturb the Flickable's absorber
/// role, it never coexists with the empty-state line, and its dot column-aligns with the dots of
/// the rows beneath while sitting centred in its own line box.
///
/// THE MEASURED NUMBERS (v0.8.186 fix wave): row height 15px at `Theme.font-body` (13px at the
/// retired `font-sm`), Flickable 333px — so the absorber is unchallenged; pinned dot x 869 ==
/// sibling dot x 869 with `padding-left: Theme.space-3` present; dot y offset 3 = floor((15−8)/2).
///
/// DECLARED LIMITATION (L28, rather than a green row that cannot redden): the rig cannot read the
/// rendered STRING, and it cannot drive the YIELD from real state — the yield is decided in Rust
/// (`support::seq_row_index` returns ≥ 0 ⇒ the tick publishes "") and the rig boots a window with
/// no callback wiring and no tick. So the yield is covered where it is decided, by the F-D unit
/// table on `seq_row_index`, and what is asserted HERE is the half the markup owns: the gate, the
/// position, and the fact that publishing "" leaves nothing behind.
///
/// FALSIFIER (L28) — the exact edits that redden: change the gate to `visible:` and the unmount
/// assert fails (the element stays in the tree); move the row below `notifflick` and the ordering
/// assert fails; give the row `vertical-stretch: 1`, or let its Text wrap, and the absorber pair
/// inverts; delete the accent dot and its own lookup panics.
#[test]
fn the_pinned_last_action_row_mounts_above_the_list_and_yields_to_it() {
    let app = boot();
    app.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    app.set_motion_ui(false);
    app.set_notif_open(true);

    let count = |id: &str| {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id).count()
    };
    let y_of = |id: &str| -> f32 {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .next()
            .unwrap_or_else(|| panic!("{id} is mounted"))
            .absolute_position()
            .y
    };

    // (1) NOTHING TO SAY — the property is "" and the row contributes no child at all. This is the
    //     state every session opens in, and the state the row returns to once a real events row
    //     carries the act's stamp (the rim moves there instead).
    app.set_last_act_text("".into());
    hover(&app, 600.0, 300.0);
    assert_eq!(count("MainWindow::lastact"), 0, "an `if`-gate contributes NO child when false — L4");
    assert_eq!(count("MainWindow::lastacttext"), 0, "…and neither does its subtree");

    // (2) AN ACT WITH NO ROW OF ITS OWN — a flag, a rating, a rotation, a grouped edit. The row
    //     mounts, and it mounts ABOVE the scrolling list: it is the current state of the history,
    //     not an entry in it, so it must not scroll away with the events.
    app.set_last_act_text("Flagged — HWU_1234".into());
    hover(&app, 600.0, 300.0);
    assert_eq!(count("MainWindow::lastact"), 1, "a composed sentence mounts exactly one pinned row");
    let h_of = |id: &str| -> f32 {
        i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .next()
            .unwrap_or_else(|| panic!("{id} is mounted"))
            .size()
            .height
    };
    // THE ABSORBER RULE (v0.8.3), measured rather than assumed: `notifflick` must stay the ONE
    // element in this column that takes the surplus, and the pinned row must hug its single line.
    // Slint's default stretch is 1 for anything without a fixed size, so a new layout dropped into
    // a column beside a `stretch-1` Flickable is exactly how that rule gets broken by accident.
    let (row_h, flick_h) = (h_of("MainWindow::lastact"), h_of("MainWindow::notifflick"));
    println!("F-E pinned row: h {row_h} | flick h {flick_h}");
    assert!(
        row_h < 40.0,
        "the pinned row hugs one elided line (got {row_h}px) — it is height-bounded by construction"
    );
    assert!(
        flick_h > 200.0,
        "the events Flickable is still the column's one absorber (got {flick_h}px) — give the          pinned row `vertical-stretch: 1` and this pair inverts"
    );
    let (row_y, list_y) = (y_of("MainWindow::lastact"), y_of("MainWindow::notifflick"));
    assert!(
        row_y < list_y,
        "the pinned row sits ABOVE the events list (row y {row_y}, list y {list_y}) — it is pinned, \
         not the newest entry"
    );

    // (3) v0.8.186 (fix wave, review finding 1): THE PANEL MUST NOT CONTRADICT ITSELF. This rig
    //     boots with an EMPTY model, which is precisely the state the pinned row exists for — an
    //     act that raises no event — so before the fix the panel rendered "No recent events."
    //     directly above "● Flagged — HWU_1234". The two sentences are mutually exclusive by
    //     construction now, and both directions are asserted because only the pair proves the gate
    //     reads BOTH terms.
    assert_eq!(
        slint::Model::row_count(&app.get_notif_model()),
        0,
        "the fixture's model is empty — the collision state"
    );
    assert_eq!(
        count("MainWindow::notifempty"),
        0,
        "with a last action to show, the panel does not also claim there are no recent events"
    );
    // (3b) v0.8.186 (fix wave, review finding 2): THE COLUMN, AND THE DOT'S OWN LINE BOX.
    //      The row's geometry was transplanted from the event-row host and no longer matched it: no
    //      `Theme.space-3` inset, so the dot sat 12px LEFT of every sibling dot, under a comment
    //      claiming sibling parity; and `y: 5px` — an optical drop onto the first line of a
    //      WRAPPING card — put it flush against the bottom of this single elided line. Both are
    //      measured here against a real sibling, which needs one row in the model.
    let rows = std::rc::Rc::new(slint::VecModel::<ui::NotifRow>::from(vec![ui::NotifRow {
        text: "Moved 12 file(s) → ./Rejected".into(),
        kind: 1,
        when: "just now".into(),
        reveal_path: "".into(),
        undoable: false,
        seq: -1,
        jump_to: -1,
        jump_name: "".into(),
        recover: false,
        open_settings: false,
        ..Default::default()
    }]));
    app.set_notif_model(rows.clone().into());
    app.set_last_act_text("Flagged — HWU_1234".into());
    hover(&app, 600.0, 300.0);
    let dot = |id: &str| -> (f32, f32, f32) {
        let e = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, id)
            .next()
            .unwrap_or_else(|| panic!("{id} is mounted"));
        (e.absolute_position().x, e.absolute_position().y, e.size().height)
    };
    let (pin_x, pin_y, pin_h) = dot("MainWindow::lastactdot");
    let (sib_x, _, _) = dot("MainWindow::nrowdot");
    println!("F-E dot column: pinned x {pin_x} | sibling x {sib_x} | pinned dot y {pin_y} h {pin_h}");
    assert_eq!(
        pin_x, sib_x,
        "the pinned row's dot COLUMN-ALIGNS with the event rows' dots — drop the row's          `padding-left` and it sits 12px to their left"
    );
    // …and the dot is centred in THIS row's line box, not dropped 5px for a wrapping card's first
    // line. The centre must land within half a pixel of the row's, and the y must be an integer
    // (the L41 floor idiom) so the 8px circle cannot straddle a device row at 150%.
    let (row_y, row_h) = {
        let e = i_slint_backend_testing::ElementHandle::find_by_element_id(&app, "MainWindow::lastact")
            .next()
            .expect("the pinned row is mounted");
        (e.absolute_position().y, e.size().height)
    };
    assert!(
        ((pin_y + pin_h / 2.0) - (row_y + row_h / 2.0)).abs() <= 0.5,
        "the dot is centred in its own line box (dot centre {}, row centre {}) — the inherited          `y: 5px` bottom-anchored it in a {row_h}px row",
        pin_y + pin_h / 2.0,
        row_y + row_h / 2.0
    );
    assert_eq!(pin_y - row_y, (pin_y - row_y).floor(), "the derived y is an integer offset (L41)");
    app.set_notif_model(std::rc::Rc::new(slint::VecModel::<ui::NotifRow>::default()).into());
    hover(&app, 600.0, 300.0);

    // (4) THE YIELD, as far as the markup owns it: publishing "" again takes the row back out of
    //     the tree — and hands the empty-state line back, since now there really is nothing. In the
    //     app the yield fires the instant a live events row carries the act's stamp — see the F-D
    //     unit table for the derivation that decides it.
    app.set_last_act_text("".into());
    hover(&app, 600.0, 300.0);
    assert_eq!(count("MainWindow::lastact"), 0, "the row yields — nothing is left behind to click");
    assert_eq!(
        count("MainWindow::notifempty"),
        1,
        "…and with neither a row nor an act, the empty-state line is the one thing said"
    );
    app.set_notif_open(false);
}

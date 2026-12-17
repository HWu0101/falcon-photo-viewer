//! WHAT A PERSON SEES OF THE LIBRARY'S SAVING (stage 5, part C; the owner's LQ13 B and LQ14 A, the main session's
//! P7 and P8 of 22 November 2026). Both in the existing notification style; no new component, no new look.
//!
//! - **Saves that fail in several folders** ([`FailureNotice`], LQ13 B "one notice with the count"): ONE red entry
//!   (the reference's kind for "⚠ Ratings not saved — ERROR"), announced once when failures begin. While it stands, a
//!   changed count rewrites the same entry (and the card, if it is the one on screen) and is not announced again; it
//!   goes when every failed folder has saved; a new failure after that announces again. Its count is the failed
//!   folders of `library_persistence::state` (Codex: unique folders with failed saves).
//! - **A close that waits for saves** ([`CloseWait`], LQ14 A "wait, with close anyway"): a first close while the
//!   Library owes saves keeps the window (`library_persistence::defer_close`). Nothing shows while the wait is under
//!   ONE SECOND, measured from the first tick that sees the close waiting on saves, by the tick's own clock; past it,
//!   the short notice says what it waits for and that a second close closes now, with the button "Close anyway" (the
//!   notice's pill, as "Open Folders panel" on the end-of-folder notice; a press is that second close). When only failed
//!   folders are left (they will not finish by themselves) it says so. The same words stand as ONE entry in the bell's
//!   list for as long as the wait lasts, with the same button (the notice goes when the list opens, and after its ten
//!   seconds); they are kept current there, and the entry goes when the wait ends. While no close is pending this costs
//!   one `Cell` read and one `Option` look a tick.
use crate::operation_notices::{join_or_push, rebuild_notif_model};
use crate::tick::NotifEntry;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn folder_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// P7's words for the failed folders (`None`: none failed). Numbers without grouping commas.
pub(crate) fn failure_words(failed: &[PathBuf]) -> Option<String> {
    match failed {
        [] => None,
        [one] => Some(tr_format!("⚠ Ratings not saved — {error}", error = folder_name(one))),
        many => Some(tr_plural!(many.len(), "⚠ Ratings not saved in {n} folder", "⚠ Ratings not saved in {n} folders")),
    }
}

/// P8's words for a close waiting on `outstanding` folders, of which `failed` failed.
pub(crate) fn close_words(outstanding: usize, failed: &[PathBuf]) -> String {
    if !failed.is_empty() && failed.len() >= outstanding {
        return match failed {
            [one] => tr_format!("Marks in {folder} could not be saved. Close again to close anyway", folder = folder_name(one)),
            many => tr_plural!(many.len(),
                "Marks in {n} folder could not be saved. Close again to close anyway",
                "Marks in {n} folders could not be saved. Close again to close anyway"),
        };
    }
    if outstanding <= 1 {
        crate::i18n::tr("Saving marks… Close again to close now").to_owned()
    } else {
        tr_plural!(outstanding,
            "Saving marks in {n} folder… Close again to close now",
            "Saving marks in {n} folders… Close again to close now")
    }
}

/// The Library's failed folders, by complete path: its sessions' failed saves and the writer's failed review tickets
/// of folders it owns. A failure of the photo view's own folder keeps the reference's own notice
/// ("⚠ Ratings not saved — ERROR"), so it is not counted twice.
pub(crate) fn failed_folders() -> Vec<PathBuf> {
    let Some(saving) = crate::library_persistence::sessions() else { return Vec::new() };
    let saving = saving.borrow();
    let mut failed: std::collections::BTreeSet<PathBuf> = saving.failed_dirs().map(Path::to_owned).collect();
    for (dir, status, _) in crate::support::outstanding_reviews(true) {
        if status == crate::support::ReviewSaveStatus::Failed && saving.contains(&dir) {
            failed.insert(dir);
        }
    }
    failed.extend(crate::library_ratings::outstanding().into_iter().filter_map(|(d, failed)| failed.then_some(d)));
    failed.into_iter().collect()
}

/// LQ13 B: the one standing entry.
#[derive(Default)]
pub(crate) struct FailureNotice {
    /// The text of the entry standing in the log (`None`: none stands).
    standing: Option<String>,
}

impl FailureNotice {
    /// Once a tick with the words for now. A new entry goes to `pending` (the tick's own queue, so it is announced as
    /// every entry is); a changed count rewrites the standing entry in `log` and on the card; none left removes it.
    /// `true`: the log changed in place (the caller rebuilds the panel's rows).
    pub(crate) fn step(&mut self, words: Option<String>, now: Instant, pending: &RefCell<Vec<NotifEntry>>,
        log: &RefCell<VecDeque<NotifEntry>>, card: &mut dyn FnMut(&str, &str)) -> bool {
        match (self.standing.take(), words) {
            (None, Some(new)) => {
                pending.borrow_mut().push(NotifEntry::error(new.clone(), now));
                self.standing = Some(new);
                false
            }
            (Some(old), Some(new)) if old != new => {
                let mut changed = false;
                for e in log.borrow_mut().iter_mut().filter(|e| e.kind == 3 && e.text == old) {
                    e.text = new.clone();
                    changed = true;
                }
                for e in pending.borrow_mut().iter_mut().filter(|e| e.kind == 3 && e.text == old) {
                    e.text = new.clone();
                }
                card(&old, &new);
                self.standing = Some(new);
                changed
            }
            (Some(old), None) => {
                let before = log.borrow().len();
                log.borrow_mut().retain(|e| !(e.kind == 3 && e.text == old));
                pending.borrow_mut().retain(|e| !(e.kind == 3 && e.text == old));
                log.borrow().len() != before
            }
            (same, _) => {
                self.standing = same;
                false
            }
        }
    }
}

/// LQ14 A: the waiting close's notice.
#[derive(Default)]
pub(crate) struct CloseWait {
    since: Option<Instant>,
    said: Option<String>,
    /// The key of the wait's entry in the bell's list (`None`: none stands).
    entry: Option<u32>,
}

/// The wait under which nothing shows.
pub(crate) const QUIET: Duration = Duration::from_secs(1);

impl CloseWait {
    /// Once a tick: `waiting` is whether a close is pending on the Library's saves. Answers the words to show when
    /// they are due or changed (`words` is asked only then).
    pub(crate) fn step(&mut self, waiting: bool, now: Instant, words: impl FnOnce() -> String) -> Option<String> {
        if !waiting {
            self.since = None;
            self.said = None;
            return None;
        }
        let since = *self.since.get_or_insert(now);
        if now.duration_since(since) < QUIET {
            return None;
        }
        let text = words();
        if self.said.as_deref() == Some(text.as_str()) {
            return None;
        }
        self.said = Some(text.clone());
        Some(text)
    }

    /// The words answered last could not be shown (the bell's list covered the card): the next step answers them again.
    pub(crate) fn unsay(&mut self) {
        self.said = None;
    }
}

/// The bell's list as the waiting close's notice writes into it: the entries, the rows drawn from them, and the folder
/// the rows are built for (`operation_notices::rebuild_notif_model`).
pub(crate) struct BellList<'a> {
    pub(crate) log: &'a RefCell<VecDeque<NotifEntry>>,
    pub(crate) model: &'a slint::VecModel<crate::ui::NotifRow>,
    pub(crate) live_dir: &'a str,
}

/// Once a tick (`settings_quit::quit_when_idle`): the waiting close's notice, when [`CloseWait::step`] has words, raised
/// as the notice with the button "Close anyway" (`show_button_toast`, the end-of-folder notice's kind). Not written
/// while the bell's list covers the card; then said at a later tick. The same words stand in the bell's list as one entry
/// with the same button, written in place when they change (its row rebuilt only then), and gone when the wait ends.
pub(crate) fn step_close_notice(app: &crate::ui::MainWindow, wait: &RefCell<CloseWait>, waiting: bool, now: Instant,
    words: impl FnOnce() -> String, counts_unread: &Cell<bool>, toast_left: &Cell<i32>, list: &BellList<'_>) {
    use crate::operation_notices::{show_button_toast, PanelButton};
    let mut wait = wait.borrow_mut();
    let said = wait.step(waiting, now, words);
    if !waiting {
        // The wait ended: its entry goes (nothing to do on every other tick).
        if let Some(key) = wait.entry.take() {
            let before = list.log.borrow().len();
            list.log.borrow_mut().retain(|e| e.key != key);
            if list.log.borrow().len() != before {
                rebuild_notif_model(list.model, &list.log.borrow(), now, list.live_dir);
            }
        }
        return;
    }
    let Some(words) = said else { return };
    let changed = match wait.entry {
        Some(key) => match list.log.borrow_mut().iter_mut().find(|e| e.key == key) {
            Some(e) if e.text != words => {
                e.text = words.clone();
                true
            }
            _ => false,
        },
        None => {
            let entry = NotifEntry::info(words.clone(), now).with_close_anyway();
            wait.entry = Some(entry.key);
            let mut log = list.log.borrow_mut();
            join_or_push(&mut log, entry);
            log.truncate(50); // the list keeps its newest 50, as `step_notifs` does
            true
        }
    };
    if changed {
        rebuild_notif_model(list.model, &list.log.borrow(), now, list.live_dir);
    }
    if !show_button_toast(app, counts_unread, toast_left, &words, PanelButton::CloseAnyway, 600_000) {
        wait.unsay();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P7's and P8's words, one folder and several, numbers without grouping commas.
    ///
    /// FALSIFIERS: swap the one-folder and many-folder arms; format the count with grouping.
    #[test]
    fn the_words_for_one_folder_and_for_several() {
        let p = |s: &str| PathBuf::from(format!("X:/lib/{s}"));
        assert_eq!(failure_words(&[]), None);
        assert_eq!(failure_words(&[p("Event")]).unwrap(), "⚠ Ratings not saved — Event");
        let many: Vec<PathBuf> = (0..1200).map(|i| p(&i.to_string())).collect();
        assert_eq!(failure_words(&many).unwrap(), "⚠ Ratings not saved in 1200 folders");
        assert_eq!(close_words(1, &[]), "Saving marks… Close again to close now");
        assert_eq!(close_words(3, &[]), "Saving marks in 3 folders… Close again to close now");
        assert_eq!(close_words(3, &[p("Event")]), "Saving marks in 3 folders… Close again to close now", "others still saving");
        assert_eq!(close_words(1, &[p("Event")]), "Marks in Event could not be saved. Close again to close anyway");
        assert_eq!(close_words(2, &[p("A"), p("B")]), "Marks in 2 folders could not be saved. Close again to close anyway");
    }

    /// LQ13 B: announced once; a changed count rewrites the same entry (log, pending, card) and announces nothing; it
    /// goes when none is left; a new failure announces again.
    ///
    /// FALSIFIERS: push a new entry on a changed count (two entries); leave the entry when none is left.
    #[test]
    fn one_standing_entry_whose_count_stays_current() {
        let (pending, log) = (RefCell::new(Vec::new()), RefCell::new(VecDeque::new()));
        let mut n = FailureNotice::default();
        let now = Instant::now();
        let mut cards = Vec::new();
        let mut card = |old: &str, new: &str| cards.push((old.to_owned(), new.to_owned()));
        n.step(Some("⚠ Ratings not saved — A".into()), now, &pending, &log, &mut card);
        assert_eq!(pending.borrow().len(), 1);
        log.borrow_mut().extend(pending.borrow_mut().drain(..)); // the tick's drain
        assert!(!n.step(Some("⚠ Ratings not saved — A".into()), now, &pending, &log, &mut card), "unchanged: nothing");
        assert!(n.step(Some("⚠ Ratings not saved in 2 folders".into()), now, &pending, &log, &mut card));
        assert!(pending.borrow().is_empty(), "not announced again");
        assert_eq!(log.borrow().iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["⚠ Ratings not saved in 2 folders"]);
        assert!(n.step(None, now, &pending, &log, &mut card), "every folder saved: the entry goes");
        assert!(log.borrow().is_empty());
        n.step(Some("⚠ Ratings not saved — B".into()), now, &pending, &log, &mut card);
        assert_eq!(pending.borrow().len(), 1, "a new failure announces again");
        assert_eq!(cards, [("⚠ Ratings not saved — A".to_owned(), "⚠ Ratings not saved in 2 folders".to_owned())]);
    }

    /// LQ14 A: nothing under one second; past it the words once, again only when they change; the end of the wait
    /// clears it; while no close is pending the words are never asked.
    ///
    /// FALSIFIERS: drop the `QUIET` test (a normal close shows the notice); restart `since` each tick (never shows).
    #[test]
    fn a_waiting_close_says_nothing_under_one_second() {
        let mut w = CloseWait::default();
        let t0 = Instant::now();
        assert_eq!(w.step(false, t0, || unreachable!("no close pending: not asked")), None);
        assert_eq!(w.step(true, t0, || "a".into()), None);
        assert_eq!(w.step(true, t0 + Duration::from_millis(900), || "a".into()), None, "under one second: nothing");
        assert_eq!(w.step(true, t0 + Duration::from_millis(1000), || "a".into()).as_deref(), Some("a"));
        assert_eq!(w.step(true, t0 + Duration::from_millis(1100), || "a".into()), None, "said once");
        assert_eq!(w.step(true, t0 + Duration::from_millis(1200), || "b".into()).as_deref(), Some("b"), "changed: said");
        assert_eq!(w.step(false, t0 + Duration::from_millis(1300), || unreachable!()), None);
        assert_eq!(w.step(true, t0 + Duration::from_millis(1400), || "a".into()), None, "a new wait starts its own second");
    }

    /// LQ14 A, THE BUTTON: a person closes while the Library still saves; past one second the notice says so with the
    /// button "Close anyway" (and no other notice's button); while the bell's list is open nothing is written, and the
    /// notice comes once the list is closed.
    ///
    /// FALSIFIER (run red): `operation_notices.rs`, `write_toast_card` without its `set_toast_close_anyway` line ("the
    /// button 'Close anyway'").
    #[test]
    fn a_waiting_close_s_notice_carries_the_button_close_anyway() {
        let app = crate::test_rig::bare();
        let (counted, left) = (Cell::new(true), Cell::new(0));
        let wait = RefCell::new(CloseWait::default());
        let (log, model) = (RefCell::new(VecDeque::new()), slint::VecModel::default());
        let list = BellList { log: &log, model: &model, live_dir: "" };
        let t0 = Instant::now();
        app.set_toast_folders(true);
        step_close_notice(&app, &wait, true, t0, || "Saving marks… Close again to close now".into(), &counted, &left, &list);
        assert!(!app.get_toast_show(), "under one second: nothing");
        app.set_notif_open(true);
        step_close_notice(&app, &wait, true, t0 + QUIET, || "Saving marks… Close again to close now".into(), &counted, &left, &list);
        assert!(!app.get_toast_show(), "the bell's list covers the card: nothing written");
        app.set_notif_open(false);
        step_close_notice(&app, &wait, true, t0 + QUIET * 2, || "Saving marks… Close again to close now".into(), &counted, &left, &list);
        assert!(app.get_toast_show(), "said once the list is closed");
        assert_eq!(app.get_toast_text().as_str(), "Saving marks… Close again to close now");
        assert!(app.get_toast_close_anyway(), "the button 'Close anyway'");
        assert!(!app.get_toast_folders() && !app.get_toast_settings(), "no other notice's button");
        crate::show_transient_toast(&app, &counted, &left, "a later notice", 5_000);
        assert!(!app.get_toast_close_anyway(), "a later notice takes it away");
    }

    /// LQ14 A, THE PRESS: the button on the real card is a second close (`close-requested`, which closes at once while a
    /// close already waits).
    ///
    /// FALSIFIER (run red): `main_window.slint`, the pill's `clicked` without `root.close-requested()` ("the press
    /// closes").
    #[test]
    fn the_button_close_anyway_is_a_second_close() {
        use i_slint_backend_testing::ElementHandle as E;
        use slint::ComponentHandle;
        let app = crate::test_rig::boot(1200.0, 800.0);
        let closes = std::rc::Rc::new(Cell::new(0));
        let c = closes.clone();
        app.on_close_requested(move || c.set(c.get() + 1));
        app.set_toast_text("Saving marks… Close again to close now".into());
        app.set_toast_close_anyway(true);
        app.set_toast_show(true);
        crate::test_rig::flush();
        let pill = E::find_by_element_type_name(&app, "PillBtn").find(|e| {
            e.query_descendants().match_type_name("Text").find_first().is_some_and(|t| t.accessible_label().is_some_and(|l| l == "Close anyway"))
        }).expect("the button on the card");
        let (x, y) = crate::test_rig::mid(crate::test_rig::rect(&pill));
        crate::test_rig::click(&app, x, y);
        crate::test_rig::flush();
        assert_eq!(closes.get(), 1, "the press closes");
        let _ = app.as_weak();
    }

    /// THE BELL'S LIST DURING THE WAIT (the owner's list of 6 December 2026, line 5: "If you open the bell's list after
    /// that notice appeared, the button is gone from the list for the rest of that wait"): a person closes while the
    /// Library still saves; past one second the notice offers "Close anyway" and the bell's list holds ONE entry with the
    /// same words and the same button. Opening the list takes the notice away, as the bell does; the entry keeps its
    /// button, the list opened once and again; changed words rewrite it in place (still one entry, an earlier
    /// notification untouched); the wait's end removes it.
    ///
    /// FALSIFIER (run red): `step_close_notice` without its entry (the `changed` match answering `false`: "one entry
    /// with the button").
    #[test]
    fn the_bell_s_list_keeps_close_anyway_for_as_long_as_the_wait_lasts() {
        use slint::Model;
        let app = crate::test_rig::bare();
        let (counted, left) = (Cell::new(true), Cell::new(0));
        let wait = RefCell::new(CloseWait::default());
        let (log, model) = (RefCell::new(VecDeque::new()), slint::VecModel::default());
        log.borrow_mut().push_front(NotifEntry::info("An earlier notification", Instant::now()));
        let list = BellList { log: &log, model: &model, live_dir: "" };
        let t0 = Instant::now();
        let step = |t: Instant, waiting: bool, words: &str| {
            step_close_notice(&app, &wait, waiting, t, || words.to_owned(), &counted, &left, &list)
        };
        let with_button = || {
            (0..model.row_count()).filter_map(|i| model.row_data(i)).filter(|r| r.close_anyway).map(|r| r.text.to_string()).collect::<Vec<_>>()
        };
        let saving = "Saving marks… Close again to close now";
        step(t0, true, saving);
        step(t0 + QUIET, true, saving);
        assert!(app.get_toast_show() && app.get_toast_close_anyway(), "the notice with its button");
        assert_eq!(with_button(), [saving], "one entry with the button");
        for (k, at) in [(0u32, QUIET * 2), (1, QUIET * 4)] {
            // The bell opens (`operation_notices::wire`, `toggle-notif`): the notice goes.
            app.set_notif_open(true);
            app.set_toast_show(false);
            step(t0 + at, true, saving);
            assert_eq!(with_button(), [saving], "the list opened ({k}): the entry keeps its button");
            assert!(!app.get_toast_show(), "nothing written over the open list");
            app.set_notif_open(false);
            step(t0 + at + QUIET, true, saving);
            assert_eq!(with_button(), [saving], "the list closed again ({k})");
        }
        let three = "Saving marks in 3 folders… Close again to close now";
        step(t0 + QUIET * 7, true, three);
        assert_eq!(with_button(), [three], "changed words: the same entry, rewritten");
        assert_eq!(log.borrow().len(), 2, "one entry for the wait beside the earlier one");
        step(t0 + QUIET * 8, false, three);
        assert!(with_button().is_empty(), "the wait's end removes it");
        assert_eq!(log.borrow().iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["An earlier notification"]);
        assert_eq!(model.row_count(), 1);
    }

    /// THE PRESS ON THE LIST'S BUTTON: the bell's list open with the waiting close's entry; its "Close anyway" is the
    /// notice's own press, a second close (`close-requested`).
    ///
    /// FALSIFIER (run red): `main_window.slint`, the row's `close-anyway` pill removed ("the button in the list").
    #[test]
    fn the_bell_s_list_s_close_anyway_is_a_second_close() {
        use i_slint_backend_testing::ElementHandle as E;
        use slint::ComponentHandle;
        let app = crate::test_rig::boot(1200.0, 800.0);
        let closes = std::rc::Rc::new(Cell::new(0));
        let c = closes.clone();
        app.on_close_requested(move || c.set(c.get() + 1));
        let row = crate::ui::NotifRow {
            text: "Saving marks… Close again to close now".into(), when: "just now".into(), seq: -1, jump_to: -1,
            close_anyway: true, ..Default::default()
        };
        app.set_notif_model(slint::ModelRc::new(slint::VecModel::from(vec![row])));
        app.set_notif_open(true);
        crate::test_rig::flush();
        let pill = E::find_by_element_type_name(&app, "PillBtn").find(|e| {
            e.query_descendants().match_type_name("Text").find_first().is_some_and(|t| t.accessible_label().is_some_and(|l| l == "Close anyway"))
        }).expect("the button in the list");
        let (x, y) = crate::test_rig::mid(crate::test_rig::rect(&pill));
        crate::test_rig::click(&app, x, y);
        crate::test_rig::flush();
        assert_eq!(closes.get(), 1, "the press closes");
        let _ = app.as_weak();
    }
}

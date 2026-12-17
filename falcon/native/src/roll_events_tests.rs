//! A photo opened from the Library says once that it cannot be moved yet (`roll_events.rs`): the opening engine's
//! events are taken every tick, and a held write shows the app's ordinary short notification. A child module of
//! `roll_view_tests.rs`: its window and its helpers. The engine is the real one (`library_open`): a session bound as
//! `main.rs` binds it, and a list installed through its own `install_context`, so a held action is the engine's own
//! `permit` saying no. Each row names the edit that makes it fail.

use super::*;
use crate::{
    folder_table::FolderTable,
    identity::{FolderIx, ShotIndex},
    library_open::{self, OpenSession, WindowEvent, WriteAction},
    roll_events,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

/// The window, a bound engine session, the notification's two cells, and a folder of the temporary files that goes
/// with the row.
struct Rig {
    app: ui::MainWindow,
    _session: Rc<RefCell<OpenSession>>,
    counts_unread: Cell<bool>,
    left: Cell<i32>,
    root: PathBuf,
    folders: Vec<FolderIx>,
}
impl Drop for Rig {
    fn drop(&mut self) {
        library_open::install_context(false, Arc::new(Vec::new()), Arc::new(ShotIndex::default()));
        let base = std::env::temp_dir().canonicalize().unwrap();
        if let Ok(path) = self.root.canonicalize() {
            if path.starts_with(base) {
                let _ = std::fs::remove_dir_all(path);
            }
        }
    }
}
impl Rig {
    fn new() -> Self {
        let app = boot(1280.0, 800.0);
        let session = Rc::new(RefCell::new(OpenSession::new(Arc::new(|| {}))));
        library_open::bind(&session);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        // the rows run side by side: the thread's id keeps two rows of one instant apart
        let root = std::env::temp_dir().join(format!("falcon-roll-events-{}-{stamp}-{:?}", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
        std::fs::create_dir(&root).unwrap();
        roll_events::SHOWN.with(|s| s.borrow_mut().clear());
        Self { app, _session: session, counts_unread: Cell::new(true), left: Cell::new(0), root, folders: Vec::new() }
    }
    /// Installs a list of two photos as the photo view's list: one in each of `names`' folders (a name twice: both in
    /// that folder). `library`: the Library opened it.
    fn install(&mut self, names: [&str; 2], library: bool) {
        let table = FolderTable::new();
        let rows = names.map(|name| {
            let dir = self.root.join(name);
            let _ = std::fs::create_dir(&dir);
            table.keep_beside(&dir.to_string_lossy())
        });
        let shots: Vec<Shot> = (0..2)
            .map(|n| Shot {
                id: n,
                name: format!("p{n}"),
                has_raw: false,
                has_jpg: true,
                raw: None,
                jpg: Some(PathBuf::from(&*rows[n].spelling).join(format!("p{n}.jpg"))),
                kind: SrcKind::Jpeg,
                cloud_placeholder: false,
                sniffed: None,
            })
            .collect();
        let shots = Arc::new(shots);
        self.folders = rows.iter().map(|row| row.folder).collect();
        let landing = table.land_list((&[], &ShotIndex::default()), &shots, &self.folders);
        library_open::install_context(library, shots, landing.index);
    }
    /// The main loop's one line.
    fn tick(&self) {
        roll_events::tick(&self.app, library_open::take_events(), &self.counts_unread, &self.left);
        flush();
    }
    /// The Library shown for a tick, then the photo view again (the person went to the roll and came back).
    fn through_the_library(&self) {
        library(&self.app, true);
        self.tick();
        library(&self.app, false);
        self.tick();
    }
    /// The messages shown since the last look.
    fn said(&self) -> Vec<String> {
        roll_events::SHOWN.with(|s| std::mem::take(&mut *s.borrow_mut()))
    }
    /// A person's act of this kind on the installed list: whether the engine held it.
    fn held(action: WriteAction) -> bool {
        !library_open::permit(action)
    }
}

/// A HELD ACTION IS SAID ONCE, with exactly the ruled words, through the ordinary notification (its text, 5 seconds
/// on screen, not a logged entry). A second and a third held action of other kinds say nothing more; neither does one
/// more while the Library is shown and stays shown. Several held actions in one tick are one message.
///
/// FALSIFIERS (`roll_events::tick`): drop the `show_transient_toast` call (no text in the window); change a word of
/// `HELD_WORDS`, or `NOTICE_MS` (the ruled 5 seconds); drop `!SAID.with(|s| s.replace(true))` (each tick with a held action says it); raise the message
/// inside the `WriteHeld` arm with `SAID` left out (three in one tick); clear `SAID` in every tick the Library is
/// shown (`if library {`) in place of the tick it becomes shown (the action while the Library stays shown says it
/// again).
#[test]
fn roll_events_a_held_write_is_said_once_with_the_ruled_words() {
    let words = "Photos opened from the Library cannot be moved yet"; // the owner's words, 24 November 2026 (P1 A's successor)
    let mut rig = Rig::new();
    rig.install(["A", "B"], true);
    rig.through_the_library();
    assert!(rig.said().is_empty(), "nothing is said before an action is held");
    assert!(Rig::held(WriteAction::Review), "the write gate holds a star on a list of several folders (its handlers route it to the Library)");
    rig.tick();
    assert_eq!(rig.said(), [words], "the first held action is said");
    assert_eq!(rig.app.get_toast_text().as_str(), words, "in the app's notification");
    assert_eq!((rig.left.get(), rig.counts_unread.get()), (5_000, false), "as a short notice of 5 seconds, not a logged entry");
    rig.app.set_toast_text("".into());
    for action in [WriteAction::Rotation, WriteAction::History, WriteAction::Files, WriteAction::FolderSettings, WriteAction::Review] {
        assert!(Rig::held(action), "{action:?} is held");
        rig.tick();
        assert!(rig.said().is_empty() && rig.app.get_toast_text().is_empty(), "{action:?}: a later held action says nothing");
    }
    // The sidecar switch is never held (`write_gate::permit`; it asks its catch-up over the list's folders,
    // `xmp_catch_up.rs`): it says nothing either.
    assert!(!Rig::held(WriteAction::Xmp), "the sidecar switch is not held");
    rig.tick();
    assert!(rig.said().is_empty() && rig.app.get_toast_text().is_empty(), "the sidecar switch says nothing");
    // several in one tick, the Library shown: one message; one more while it stays shown: nothing
    library(&rig.app, true);
    rig.tick();
    for action in [WriteAction::Review, WriteAction::Rotation, WriteAction::Files] {
        assert!(Rig::held(action));
    }
    rig.tick();
    assert_eq!(rig.said(), [words], "three held actions in one tick are one message");
    rig.tick();
    assert!(Rig::held(WriteAction::Review));
    rig.tick();
    assert!(rig.said().is_empty(), "the Library stayed shown: it was not shown AGAIN");
}

/// AFTER THE LIBRARY HAS BEEN SHOWN AGAIN the next held action says it again, once. Ticks in the photo view, however
/// many, do not bring it back.
///
/// FALSIFIERS (`roll_events::tick`): drop `SAID.with(|s| s.set(false));` (never again); clear `SAID` when the Library
/// is NOT shown (`if !library`) (every held action in the photo view says it).
#[test]
fn roll_events_it_is_said_again_only_after_the_library_was_shown_again() {
    let mut rig = Rig::new();
    rig.install(["A", "B"], true);
    rig.through_the_library();
    assert!(Rig::held(WriteAction::Review));
    rig.tick();
    assert_eq!(rig.said().len(), 1, "the first");
    for _ in 0..5 {
        rig.tick();
    }
    assert!(Rig::held(WriteAction::Rotation));
    rig.tick();
    assert!(rig.said().is_empty(), "the photo view stayed shown: silent");
    rig.through_the_library();
    assert!(rig.said().is_empty(), "showing the Library says nothing by itself");
    assert!(Rig::held(WriteAction::Rotation));
    rig.tick();
    assert_eq!(rig.said(), [roll_events::HELD_WORDS], "after the Library was shown again: said again");
    assert!(Rig::held(WriteAction::Review));
    rig.tick();
    assert!(rig.said().is_empty(), "and once");
}

/// A LIST OF ONE FOLDER the Library opened, and AN ORDINARY LIST: the engine holds nothing, no event is made and
/// nothing is said. (A row of the engine's own rule beside `write_gate.rs`'s: here it pins that the message hangs on
/// the engine's event and on nothing else.)
///
/// FALSIFIER (`roll_events::tick`): say the message when `library_open::library_installed()` (a list the Library
/// opened, of one folder, says it); or on every tick the photo view is shown.
#[test]
fn roll_events_a_list_of_one_folder_and_an_ordinary_list_say_nothing() {
    let mut rig = Rig::new();
    for (names, library_list) in [(["A", "A"], true), (["A", "B"], false), (["A", "A"], false)] {
        rig.install(names, library_list);
        rig.through_the_library();
        for action in [WriteAction::Review, WriteAction::Rotation, WriteAction::History, WriteAction::Files] {
            assert!(!Rig::held(action), "{names:?}, opened by the Library: {library_list}: {action:?} is not held");
        }
        rig.tick();
        assert!(rig.said().is_empty() && rig.app.get_toast_text().is_empty(), "{names:?}, {library_list}: nothing is said");
        assert_eq!(rig.left.get(), 0, "and no notification's time was started");
    }
}

/// A folder step inside a run and a window move both leave the held write's notice available.
#[test]
fn roll_events_a_step_inside_a_run_and_a_window_move_say_nothing() {
    let mut rig = Rig::new();
    rig.install(["A", "B"], true);
    rig.through_the_library();
    let others = || {
        vec![
            WindowEvent::FolderEntered { folder: rig.folders[1], path: rig.root.join("B"), entered_run: false,
                place: Arc::from([Arc::from("B")]), cut: crate::roll_model::Cut::Folder, top: Arc::new(rig.root.clone()) },
            WindowEvent::WindowMoved { range: 0..2, photo: PhotoKey { folder: 0, row: 1 } },
        ]
    };
    roll_events::tick(&rig.app, others(), &rig.counts_unread, &rig.left);
    flush();
    assert!(rig.said().is_empty() && rig.app.get_toast_text().is_empty() && rig.left.get() == 0, "nothing is shown for them");
    for action in [WriteAction::Review, WriteAction::Files] {
        assert!(Rig::held(action));
    }
    rig.tick();
    assert!(library_open::take_events().is_empty(), "the tick took everything the engine had to say");
    assert_eq!(rig.said().len(), 1, "and the held write is said: the other events did not use the message up");
    let mut mixed = others();
    mixed.insert(1, WindowEvent::WriteHeld { action: WriteAction::Review });
    roll_events::tick(&rig.app, mixed, &rig.counts_unread, &rig.left);
    assert!(rig.said().is_empty(), "once");
}

/// With no engine session the tick's hand-over does nothing: no event, no message, the notification untouched. That
/// the events are taken in one place is the rule `the_engine_s_events_are_taken_in_one_place` (source_rules_tests).
///
/// FALSIFIER: let `roll_events::tick` say something for an empty list of events.
#[test]
fn roll_events_the_tick_takes_the_events_in_one_place() {
    let app = boot(1280.0, 800.0);
    let (counts_unread, left) = (Cell::new(true), Cell::new(0));
    roll_events::SHOWN.with(|s| s.borrow_mut().clear());
    app.set_toast_text("kept".into());
    for on in [true, false, false] {
        library(&app, on);
        assert!(library_open::take_events().is_empty(), "no session: no events");
        assert!(library_open::permit(WriteAction::Review), "and nothing is held");
        roll_events::tick(&app, library_open::take_events(), &counts_unread, &left);
        flush();
    }
    assert!(roll_events::SHOWN.with(|s| s.borrow().is_empty()), "nothing is said");
    assert_eq!((app.get_toast_text().as_str(), counts_unread.get(), left.get()), ("kept", true, 0), "the notification is untouched");
}

/// Exercise the window's actual notification card, including its folder button, with both language choices.
#[test]
fn roll_events_translate_the_card_and_keep_the_folder_names() {
    let mut rig = Rig::new();
    rig.install(["A", "B"], true);
    let entered = || WindowEvent::FolderEntered {
        folder: rig.folders[1], path: rig.root.join("B"), entered_run: true,
        place: Arc::from([Arc::from("Trip"), Arc::from("B")]),
        cut: crate::roll_model::Cut::Folder, top: Arc::new(rig.root.clone()),
    };
    let show = |event| {
        roll_events::tick(&rig.app, vec![event], &rig.counts_unread, &rig.left);
        rig.app.get_toast_text()
    };
    assert_eq!(show(entered()).as_str(), "Now in Trip › B");
    crate::i18n::use_test_pack("zh-CN", "none", include_str!("../translations/zh-CN.json"));
    assert_eq!(show(entered()).as_str(), "已进入 Trip › B");
    assert_eq!(show(WindowEvent::EndOfList).as_str(), "已到此文件夹末尾。在文件夹面板中显示同级文件夹即可继续浏览。");
    assert!(rig.app.get_toast_folders());
    assert_eq!(show(WindowEvent::WriteHeld { action: WriteAction::Files }).as_str(), "暂时无法移动从图库打开的照片");
    assert!(!rig.app.get_toast_folders());
    crate::i18n::use_english();
}

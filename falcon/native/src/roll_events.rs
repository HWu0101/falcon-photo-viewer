//! The interface's side of the opening engine's events (`library_open::take_events`; the caller contract:
//! `CODEX-B3-step7-engine.md`). List-end events follow the scope in `review_pin`.
//!
//! - [`crate::library_bridge::frame_events`] drains the event queue once a tick.
//! - A step past the end (the list's last photo, `review_pin::note_step`) shows [`END_WORDS`] with the pill "Open
//!   Folders panel", once in this run: the request stays available until its card has really been written where it
//!   can be seen (not while the bell's panel covers the card: `show_button_toast`). A held write or folder transition
//!   taking the card in the same tick leaves the request available too.
//! - **A held write** (`WriteHeld`): a photo opened from the Library can sit in a list of several folders. Its stars,
//!   flags, rejects and turns go through the Library's manager (stage 5: `library_marks.rs`, `roll_turns.rs`); the
//!   engine still holds every file action, the old one-folder sidecar sync of the list and sort on such a list, and an
//!   Undo or Redo whose newest act is one of those (its `write_gate`; a list of one folder stays editable, and automatic
//!   saves make no event). The sidecar switch is never held: it asks its catch-up over the list's folders
//!   (`xmp_catch_up.rs`), and with it on a star there reaches its sidecar through the manager. A turn or
//!   an Apply of the photo view on one folder is held the same way while a Library Apply holds that folder. The key or
//!   button does nothing, and the app's ordinary short notification says [`HELD_WORDS`], ONCE: for the first held
//!   action only, whatever the kinds of the later ones, and several in one tick are one message. It is said again
//!   only after the Library has been shown again in between (the person went back to the roll and opened a photo
//!   anew): [`SAID`] is cleared in the tick the Library becomes shown (`library-view` turns true), not in each tick it
//!   stays shown.
//! - A step into another run in Folder shows its place. When several steps arrive together, only
//!   the notice names the last run. A held write that needs its first notice takes priority.
//!   Steps inside a merged group or the original Timeline and window moves stay quiet.
//!   A revealed outer folder uses the normal Folder transition, including around a Timeline list.
use crate::{library_open::WindowEvent, roll_model::Cut, ui::MainWindow};
use crate::operation_notices::{show_button_toast, PanelButton};
use std::cell::Cell;

/// What a held write says (plain text for now, not translated; the owner's words, 24 November 2026: "that wording's
/// fine").
pub(crate) const HELD_WORDS: &str = "Photos opened from the Library cannot be moved yet";
const NOW_IN: &str = "Now in ";
/// What the end-of-folder notice says. FIRST IDEA of the main session (30 November 2026), not the owner's words; the
/// owner, 18 November 2026: "Its words are a first idea, theirs to set". Its pill's words are the window's (main_window.slint,
/// the card's "Open Folders panel"). Plain text as its siblings, not translated.
pub(crate) const END_WORDS: &str = "End of this folder. Show the folders next to it in the Folders panel to keep going.";
/// The short notices (the held write, "Now in …" and the end of a folder) use the same time on screen.
const NOTICE_MS: i32 = 5_000;

fn shows_run(cut: Cut, entered_run: bool) -> bool {
    cut == Cut::Folder && entered_run
}

thread_local! {
    /// The message was said since the Library last became shown.
    static SAID: Cell<bool> = const { Cell::new(false) };
    /// Lives for the UI thread's whole run, including folder changes and returns to the Library.
    static END_NOTICE_SHOWN: Cell<bool> = const { Cell::new(false) };
    /// The Library was shown at the tick before.
    static LIBRARY_SHOWN: Cell<bool> = const { Cell::new(false) };
    /// Each message shown (the rows read them).
    #[cfg(test)]
    pub(crate) static SHOWN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A held act reached from the Library itself (stage 5: Ctrl+Z or Ctrl+Y whose newest act is a delete or a move,
/// `transfers.rs`): the same notice under the same once-per-visit rule as a held write of the engine's list.
pub(crate) fn say_held(app: &MainWindow, counts_unread: &Cell<bool>, toast_left: &Cell<i32>) {
    if SAID.with(|s| s.replace(true)) {
        return;
    }
    crate::show_transient_toast(app, counts_unread, toast_left, HELD_WORDS, NOTICE_MS);
    #[cfg(test)]
    SHOWN.with(|s| s.borrow_mut().push(HELD_WORDS.to_owned()));
}

/// One tick's events from `library_open::take_events()`.
/// `counts_unread` and `toast_left` are the notification's own two cells, as every caller of
/// `show_transient_toast` passes them.
pub(crate) fn tick(app: &MainWindow, events: Vec<WindowEvent>, counts_unread: &Cell<bool>, toast_left: &Cell<i32>) {
    tick_with_end_card(app, events, counts_unread, toast_left, || {
        show_button_toast(app, counts_unread, toast_left, END_WORDS, PanelButton::OpenFolders, NOTICE_MS)
    });
}

fn tick_with_end_card(
    app: &MainWindow,
    events: Vec<WindowEvent>,
    counts_unread: &Cell<bool>,
    toast_left: &Cell<i32>,
    show_end: impl FnOnce() -> bool,
) {
    let library = app.get_library_view();
    let was = LIBRARY_SHOWN.with(|l| l.replace(library));
    if library && !was {
        SAID.with(|s| s.set(false));
    }
    let mut end = false;
    let mut held = false;
    let mut last_run = None;
    for event in events {
        match event {
            WindowEvent::EndOfList => end = true,
            WindowEvent::WriteHeld { .. } => held = true,
            WindowEvent::FolderEntered { cut, entered_run, place, top, .. } => {
                if shows_run(cut, entered_run) {
                    last_run = Some((place, top));
                }
            }
            WindowEvent::WindowMoved { .. } => {}
        }
    }
    let words = if held && !SAID.with(|s| s.replace(true)) {
        HELD_WORDS.to_owned()
    } else if let Some((place, top)) = last_run {
        let name = if place.is_empty() {
            top.file_name().unwrap_or(top.as_os_str()).to_string_lossy()
        } else {
            place.join(" › ").into()
        };
        format!("{NOW_IN}{name}")
    } else {
        if end {
            END_NOTICE_SHOWN.with(|shown| {
                if !shown.get() && show_end() {
                    shown.set(true);
                }
            });
        }
        return;
    };
    crate::show_transient_toast(app, counts_unread, toast_left, &words, NOTICE_MS);
    #[cfg(test)]
    SHOWN.with(|s| s.borrow_mut().push(words));
}

#[cfg(test)]
#[path = "roll_events_end_tests.rs"]
mod end_tests;

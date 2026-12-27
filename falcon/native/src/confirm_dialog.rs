//! THE CONFIRM DIALOG: ITS SPEC, ITS ONE DOOR AND ITS ONE DISPATCHER (the clean-up's step 1.5, slices (a) to (c), 23
//! November 2026, on the owner's rules: a variation is declared data; a fact has one writer).
//!
//! The confirm dialog (`main_window.slint`, `if root.dim-cf : cfhost := ModalHost`) asks one question at a time, a
//! [`ConfirmKind`] each (the window's `confirm-kind`; 0 is closed). What a kind shows is ONE pure function, [`spec`]:
//! the kind and its [`Facts`] (what the features told it, the counts) give a [`ConfirmSpec`], which says what is drawn and what Enter answers, never which kind it is. [`publish`] writes it into
//! the window's three properties (`confirm-words`, `confirm-notices`, `confirm-buttons`; their shape and its reasons:
//! `modal_host.slint`), only what differs from the last spec published. THE MARKUP DRAWS THOSE THREE AND NOTHING ELSE:
//! the count, its colour, the title, the body, the warning lines, the buttons and the card's width all come from the
//! spec; the copy's own controls (what to copy, "Include N rejected photos?") stay markup, mounted by the spec's
//! `extra`, with their state in the window's root.
//!
//! WHAT THE FEATURES TELL IT: the counts, words and warning lines another feature composes for this dialog alone are
//! [`Told`], plain state in this feature's [`State`], written only through its commands (`State::tell_copy`,
//! `tell_delete`, ...: one a writer's intent, called where the writer composed the words, at the same moment). The facts
//! are what was told plus the five counts the window holds because its markup reads them too ([`Facts::read`]).
//!
//! THE ONE DOOR, [`ask`]: it reads the facts, builds the spec, publishes it, THEN sets `confirm-kind`, all in one
//! synchronous call, so the first frame that draws the dialog has its words. Every open goes through it, at the place
//! the open stood before (what a site sets before the open stays before, a stash set after stays after): the Rust
//! sites call it; the markup's three (the Review panel's Copy, Move rejected and Discard rotations in the photo view)
//! call the window's `confirm-ask(kind)`, whose handler [`wire_markup`] sets. Over the Library the panel's Apply and
//! Discard rotations ask Rust first (`library_rotations.rs`), which tells the Library's count and asks through the door. A close writes 0 wherever it happens (an answer, a folder
//! swap, an undo, a refused start); a closed dialog needs no spec.
//!
//! THE ONE DISPATCHER, [`answer`]: a press on a button, Escape and Enter each call the window's `confirm-answer` (the
//! button's place, or `ConfirmVia.escape` / `ConfirmVia.enter`), and [`answer`] finds the answer in the spec the window
//! holds (a button that takes no press refuses) and performs it in one match on the kind and the answer, calling the
//! window's callbacks (`copy-picks`, `move-rejects`, ...). Its comment holds the order trap of the export's questions.
//!
//! THE LIVE STEP, [`frame`]: once a tick, after the steps that write the facts (the Review selection's, the delete
//! feature's count of `./Rejected`, the rotations'). Closed, it reads one property and returns; open, it reads the
//! facts (what was told among them) and builds and publishes only when they or the kind differ from its last read. So kind 1's words follow its
//! controls in the same tick as the composer that writes them, kind 3's count re-probed after the open lands, and the
//! counts the tick publishes for kinds 2, 4, 5 and 7 stay live.
//!
//! WHERE THE CODE IS: everything that needs only the window is `confirm_dialog_core.rs` (re-exported here; its header
//! says why the cut is there: the picture lanes compile it); this file adds the frame's step and the app's wiring, and
//! mounts the rows.
//!
//! A NEW FACT a feature composes for this dialog: one field of [`Told`] (its default in `Told::default`), one command on
//! [`State`] (or a field added to the writer's own command), the writer's call, its read in [`spec`], and its lines in
//! `confirm_dialog_tests.rs` (`reads`, `write_facts`, `changed`). No window property.
//!
//! A NEW KIND: one member of [`ConfirmKind`] (the next number), one arm of [`spec`] (its words, buttons and what Enter
//! answers), its arms in [`answer`]'s match (the compiler names the missing ones), and the rows of
//! `confirm_dialog_tests.rs` (its words as a person reads them, in each language) and `confirm_answers_tests.rs`.
//!
//! Readable by others: [`ask`] (the door, for a site that opens the dialog), the commands `State::tell_*` (for a writer)
//! and [`ConfirmKind`].

#[path = "confirm_dialog_core.rs"]
mod core_parts;
pub(crate) use core_parts::*;

use falcon_ui::MainWindow;

use crate::window_state::Frame;

/// The frame pipeline's step (`frame_control.rs`), after the steps that write the facts.
pub(crate) fn frame(frame: &Frame<'_>) {
    step(frame.app, &frame.shared.confirm_dialog);
}

pub(crate) fn wire(app: &MainWindow, shared: &crate::Shared) {
    wire_markup(app, shared.confirm_dialog.clone());
}

#[cfg(test)]
#[path = "confirm_dialog_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "confirm_answers_tests.rs"]
mod answers_tests;

#[cfg(test)]
#[path = "confirm_told_tests.rs"]
mod told_tests;

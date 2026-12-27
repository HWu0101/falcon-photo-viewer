//! THE CONFIRM DIALOG'S PARTS THAT NEED ONLY THE WINDOW (the clean-up's step 1.5, slices (b) and (c), 23 November
//! 2026): the kinds, what the features have told the dialog and the commands that tell it, the facts, the spec and its
//! constructors, the publisher, the door, the live step's work, the one dispatcher of the answers, and the wiring of
//! the window's markup to the door and the dispatcher. How the dialog works is the header of the feature's file,
//! `confirm_dialog.rs`, which adds the frame's step and the app's wiring and re-exports this.
//!
//! WHY THE CUT IS HERE: everything in this file needs only the window (`falcon_ui`, `slint`) and two word lookups,
//! `crate::i18n::{tr, tr_counted}`; the frame's step needs the app's `Frame` and the app's wiring its `Shared`,
//! which only the app has. So the picture lanes (`platform-tests/stage_look.rs`) compile this file as it stands, with
//! an English stand-in for the two lookups (the lanes draw in English, and the app's lookup needs the language packs
//! its build embeds), wire it with [`wire_markup`] as the app does, and open every kind through the same door, spec
//! and publisher as the app: no lane writes the dialog's words itself. The lanes are built with `cfg(test)` on, so
//! the rows are mounted from the feature's file, not from here, and read the state through the test-only accessors.

use std::cell::RefCell;
use std::rc::Rc;

use falcon_ui as ui;
use slint::{ComponentHandle, Model, SharedString, VecModel};
use ui::MainWindow;

use crate::i18n;

/// The questions, with the numbers `confirm-kind` has for them (0, closed, is no member).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfirmKind {
    /// Copy the shown set to `./Picks`.
    CopyPicks = 1,
    /// Move the rejects to `./Rejected`.
    MoveRejects = 2,
    /// Empty `./Rejected` to the bin (or for good, on a drive without one).
    EmptyRejected = 3,
    /// Discard the manual rotations.
    DiscardRotations = 4,
    /// Write the rotations into the photos.
    ApplyRotations = 5,
    /// Delete one photo, or a selection.
    Delete = 6,
    /// Write XMP sidecars (turning the sync on).
    WriteSidecars = 7,
    /// Export: files already exist.
    ExportCollide = 8,
    /// Export: cloud-only photos will download first.
    ExportCloud = 9,
    /// Reveal photos that lie in several folders: the file manager is asked once for each folder (`clipboard::reveal_photos`).
    RevealFolders = 10,
    /// Leave an ordinary folder with edits that could not be saved.
    LeaveFolder = 11,
    /// Auto-orient is off. Review the pending rotations without writing to the photos.
    ReviewRotations = 12,
}

impl ConfirmKind {
    pub(crate) const ALL: [ConfirmKind; 12] = [
        ConfirmKind::CopyPicks,
        ConfirmKind::MoveRejects,
        ConfirmKind::EmptyRejected,
        ConfirmKind::DiscardRotations,
        ConfirmKind::ApplyRotations,
        ConfirmKind::Delete,
        ConfirmKind::WriteSidecars,
        ConfirmKind::ExportCollide,
        ConfirmKind::ExportCloud,
        ConfirmKind::RevealFolders,
        ConfirmKind::LeaveFolder,
        ConfirmKind::ReviewRotations,
    ];

    /// The kind `confirm-kind` holds, `None` while it is closed (0) or holds no kind.
    pub(crate) fn from_raw(raw: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|k| *k as i32 == raw)
    }
}

/// What a button answers; what each answer does to each kind is [`answer`]'s one match.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ConfirmAnswer {
    #[default]
    Cancel,
    /// The safe middle choice of a row of three (the delete's "Mark as rejected", the export's "Skip existing").
    Alternate,
    Primary,
}

/// One button: its words, its tone, whether it is the row's solid primary, whether it takes a press, and its answer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpecButton {
    pub text: SharedString,
    pub tone: ui::DialogTone,
    pub primary: bool,
    pub enabled: bool,
    pub answer: ConfirmAnswer,
}

/// What the dialog draws, in its order: the heading (when it has words: the Library's delete over several folders),
/// the count (when shown) in its colour beside the title, the body (when it has words), the per-folder list (when it
/// has lines: the Library's file actions over several folders, one line a folder, scrolling inside the dialog), the
/// extra controls, the notices (warning lines, each shown only when it has words), the row of buttons; the card's
/// width class; and what Enter answers. No kind number: a spec says what is drawn and answered, never which kind it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ConfirmSpec {
    pub heading: SharedString,
    pub list: Vec<SharedString>,
    /// The copy's switch "COPY TO" is shown (the Library's copy, each time).
    pub places: bool,
    /// The copy's rejected photos' row counts the Library's set (`lib-out-reject-count`), not the open folder's.
    pub library: bool,
    pub show_count: bool,
    pub count: i32,
    pub count_tone: ui::ConfirmCountTone,
    pub title: SharedString,
    pub body: SharedString,
    pub notices: Vec<SharedString>,
    pub buttons: Vec<SpecButton>,
    pub wide: bool,
    pub extra: ui::ConfirmExtra,
    /// What Enter answers: the button that gives this answer, when it takes a press (else Enter does nothing). The
    /// primary only for the safe copy; Cancel on every other kind, so a stray Return never moves, empties, discards,
    /// writes, deletes, overwrites or downloads.
    pub enter: ConfirmAnswer,
}

/// WHAT THE APP'S FEATURES HAVE TOLD THE DIALOG: the counts, titles, bodies, labels and warning lines they compose for
/// it and nothing else shows. Plain Rust state in this feature's [`State`], written only through its commands
/// (`State::tell_*`, one a writer's intent), so a new fact costs a field here and a command, not a window property any
/// code could write. Read by [`Facts::read`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Told {
    /// The export's collision question: how many files exist (`transfers::export_web`'s pre-run scan), and the words
    /// beside that number ("of 12 already exist", `support::web_collide_title`; its total counts only the files the
    /// run would write, so a RAW-only pick and an undecodable source are not in it).
    pub web_collide_count: i32,
    pub web_collide_title: SharedString,
    /// The export's cloud question: how many photos would download first (`transfers::ask_cloud`).
    pub web_cloud_count: i32,
    /// Whose export the two questions (kinds 8 and 9) are about: the photo view's, or the Library's (told by
    /// `library_export.rs` with its numbers over every destination folder); the answer goes back to the asker
    /// ([`answer`]).
    pub export_asker: ExportAsked,
    /// The copy's title and body, from the Review selection's output pass (`support::out_confirm_title` / `_body`).
    pub out_confirm_title: SharedString,
    pub out_confirm_body: SharedString,
    /// The empty's words, following its route (the bin, or for good on a drive without one; `support::empty_words`).
    pub empty_confirm_title: SharedString,
    pub empty_confirm_body: SharedString,
    pub empty_confirm_label: SharedString,
    /// The delete's words, one photo or a selection (`one_delete_words`, `support::bulk_delete_words`).
    pub delete_title: SharedString,
    pub delete_body: SharedString,
    pub delete_confirm_label: SharedString,
    /// The collision question's body (`platform::overwrite_confirm_body`).
    pub overwrite_confirm_body: SharedString,
    /// The warning lines, each shown only when it has words: the copy's two (a rotation not yet written into the
    /// file; cloud-only files that will download), the move's and the apply's cloud line.
    pub copy_rot_notice: SharedString,
    pub copy_cloud_notice: SharedString,
    pub move_cloud_notice: SharedString,
    pub apply_cloud_notice: SharedString,
    /// Whose turns the rotation pair (kinds 4 and 5) asks about: the open folder's (the count is the window's
    /// `count-rotated`), or the Library's, told by its question (`library_rotations.rs`) with its count of photos and
    /// the number of folders holding them; the answer goes back to the asker ([`answer`]).
    pub rotations: RotationsAsked,
    pub rotation_review: RotationReview,
    /// Whose files the copy, the move, the empty and the delete (kinds 1, 2, 3 and 6) ask about: the open folder's (the
    /// words and counts above), or the Library's, told by its question (`library_file_ops.rs`) with everything the
    /// dialog says; the answer goes back to the asker ([`answer`]).
    pub files: FilesAsked,
    /// The reveal's question (kind 10): how many photos, and its two lines (`clipboard::reveal_photos` tells them,
    /// composed by `clipboard::reveal_words` with the folders and the platform's file manager).
    pub reveal_question: RevealAsked,
    /// Whose rated photos the sidecar catch-up (kind 7) asks about: the open folder's (the count is the window's
    /// `count-rated`), or those of several folders (the Library's, or the photo view's list of several folders), told
    /// by `xmp_catch_up.rs` with the rated photos and the folders holding them.
    pub sidecars: SidecarsAsked,
    /// Over several folders, the sentence saying how many folders were left out because their saved review data could
    /// not be read ("" for none; `xmp_catch_up::unreadable_words`; the owner, 13 December 2026, answer 2(b) B): the
    /// last sentence of kind 7's body.
    pub sidecars_unread: SharedString,
}

/// Whose rated photos kind 7 asks about ([`Told::sidecars`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SidecarsAsked {
    /// The open folder's: the photo view's own question.
    #[default]
    Folder,
    /// Several folders' (`xmp_catch_up.rs`): the rated photos, and how many folders hold them (named in the title
    /// when two or more, after the rotation questions' pattern: the main session's decision, 7 December 2026).
    Folders { photos: i32, folders: i32 },
}

/// The checked count and warnings for Apply with Auto-orient off, frozen at the question.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RotationReview {
    pub photos: i32,
    pub body: SharedString,
    pub warnings: Vec<SharedString>,
}

/// What the reveal's question (kind 10) says ([`Told::reveal_question`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RevealAsked {
    pub photos: i32,
    pub title: SharedString,
    pub body: SharedString,
}

/// Whose files kinds 1, 2, 3 and 6 ask about ([`Told::files`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum FilesAsked {
    /// The open folder's: the photo view's own question.
    #[default]
    Folder,
    /// The Library's, over every folder of its roll the action touches.
    Library(LibraryFiles),
}

/// What the Library's file question says (`library_file_ops.rs` composes it; over several folders the owner's picked
/// words of 27 November 2026, over one folder the photo view's own).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LibraryFiles {
    /// The big count (photos; files for the empty) and whether the primary button takes a press (something to act on).
    pub count: i32,
    pub enabled: bool,
    /// The delete's heading above the count line ("Delete 12 photos?"; "" for none).
    pub heading: SharedString,
    /// The words beside the count and the body ("" for both: the kind's own words, the move over one folder).
    pub title: SharedString,
    pub body: SharedString,
    /// One line a folder (none over one folder).
    pub list: Vec<SharedString>,
    /// Warning lines (files that cannot come back, among others that can).
    pub notices: Vec<SharedString>,
    /// The primary button's words ("" for the kind's own).
    pub label: SharedString,
    /// The copy's switch "COPY TO" is shown.
    pub places: bool,
    /// The built dialog without a count (the delete of one photo, or of several photos of one folder).
    pub plain: bool,
}

/// Whose export the export's two questions ask about ([`Told::export_asker`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ExportAsked {
    /// The photo view's run over its open folder (`transfers.rs`).
    #[default]
    Folder,
    /// The Library's run over the Review panel's set, in every folder it lies in (`library_export.rs`).
    Library,
}

/// Whose turns the rotation pair asks about ([`Told::rotations`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RotationsAsked {
    /// The open folder's: the photo view's own question.
    #[default]
    Folder,
    /// The Library's, in every folder of its roll: the photos holding turns, and how many folders they lie in (named
    /// in the words when two or more: the owner's pick of 24 November 2026).
    Library { photos: i32, folders: i32 },
}

impl Default for Told {
    /// What the dialog holds before a feature tells it anything: the bytes the window's properties held as their
    /// defaults before they left the window. The trash words are Windows' ("Recycle Bin"), the byte-identity fallback
    /// `main.rs::windows_strings_unchanged` pins; the app's start-up tells the platform's own words at once
    /// (`platform::empty_confirm_title`, `empty_rejected_confirm_body`, `overwrite_confirm_body`, the `PLATFORM`
    /// table's `empty_to_trash` and `move_to_trash`). The copy's title and the delete's title and label stand until
    /// their writers run (the output pass's first tick; every open of the delete).
    fn default() -> Self {
        Told {
            web_collide_count: 0,
            web_collide_title: SharedString::new(),
            web_cloud_count: 0,
            export_asker: ExportAsked::Folder,
            out_confirm_title: tr("picks → copy to ./Picks"),
            out_confirm_body: SharedString::new(),
            empty_confirm_title: "files in ./Rejected → Recycle Bin".into(),
            empty_confirm_body: "Sends every file currently in ./Rejected to the OS Recycle Bin — recoverable from there until you empty the bin. Photos NOT yet moved to ./Rejected are untouched.".into(),
            empty_confirm_label: tr("Empty to Bin"),
            delete_title: tr("Delete photo?"),
            delete_body: SharedString::new(),
            delete_confirm_label: tr("Move to Recycle Bin"),
            overwrite_confirm_body: "Overwrite re-renders those files and replaces them in place — the old versions are gone for good, not moved to the Recycle Bin (each replacement is atomic, so a file is never left half-written). Skip existing leaves them untouched and exports the rest. To keep both versions, cancel and turn on “Append the preset name to filenames”.".into(),
            copy_rot_notice: SharedString::new(),
            copy_cloud_notice: SharedString::new(),
            move_cloud_notice: SharedString::new(),
            apply_cloud_notice: SharedString::new(),
            rotations: RotationsAsked::Folder,
            rotation_review: RotationReview::default(),
            files: FilesAsked::Folder,
            reveal_question: RevealAsked::default(),
            sidecars: SidecarsAsked::Folder,
            sidecars_unread: SharedString::new(),
        }
    }
}

/// Everything a kind shows that is not its own words: what the features told the dialog ([`Told`]), the counts the
/// window holds, and whether anything can be copied. Read by ONE function, [`Facts::read`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Facts {
    pub told: Told,
    /// The counts stay window properties because the markup reads them too (each field is named after its property):
    /// the Review panel's Copy and Empty buttons (`count-out-col1`, `count-bin`), its counts (`count-rotated`, and
    /// `count-rated` through `rv-count-rated`), the title bar's chips (`count-rejects`).
    pub count_out_col1: i32,
    pub count_rejects: i32,
    pub count_bin: i32,
    pub count_rated: i32,
    pub count_rotated: i32,
    /// The Reviewed view holds something to copy (`count-out-col1 > 0`): kind 1's Copy takes a press.
    pub can_copy: bool,
}

impl Facts {
    /// The facts as the window and the state hold them now.
    pub(crate) fn read(app: &MainWindow, state: &State) -> Self {
        let count_out_col1 = app.get_count_out_col1();
        Facts {
            told: state.told.borrow().clone(),
            count_out_col1,
            count_rejects: app.get_count_rejects(),
            count_bin: app.get_count_bin(),
            count_rated: app.get_count_rated(),
            count_rotated: app.get_count_rotated(),
            can_copy: count_out_col1 > 0,
        }
    }
}

/// A counted phrase without its number (the count stands beside it, in its own Text): `i18n::tr_counted`, the marked
/// lookup of such a phrase (the checker reads the two literals of every call as a counted message). Not
/// `i18n::tr(one)`, which gives English for a plural-form entry. Recomposed on every build of the spec, so it follows
/// the count.
fn tr_counted(one: &'static str, other: &'static str, n: i32) -> SharedString {
    i18n::tr_counted(one, other, u64::try_from(n).unwrap_or(0)).into()
}

fn tr(english: &'static str) -> SharedString {
    i18n::tr(english).into()
}

/// The rotation pair's count: the open folder's, or the Library's that its question told.
fn rotations_count(f: &Facts) -> i32 {
    match f.told.rotations {
        RotationsAsked::Folder => f.count_rotated,
        RotationsAsked::Library { photos, .. } => photos,
    }
}

/// The folders the Library's question names (two or more hold its turns), else `None`.
fn library_folders(f: &Facts) -> Option<i32> {
    match f.told.rotations {
        RotationsAsked::Library { folders, .. } if folders >= 2 => Some(folders),
        _ => None,
    }
}

/// Kind 7's count: the open folder's rated photos, or those of the several folders its asker told.
fn sidecars_count(f: &Facts) -> i32 {
    match f.told.sidecars {
        SidecarsAsked::Folder => f.count_rated,
        SidecarsAsked::Folders { photos, .. } => photos,
    }
}

/// A counted phrase that holds its own number (`{n}`: the folders the Library's question names, beside the count of
/// photos), its number put in.
fn with_n(phrase: SharedString, n: i32) -> SharedString {
    phrase.as_str().replace("{n}", &n.to_string()).into()
}

/// The notices that have words, in the order given.
fn notices<const N: usize>(lines: [&SharedString; N]) -> Vec<SharedString> {
    lines.into_iter().filter(|l| !l.is_empty()).cloned().collect()
}

/// THE CONSTRUCTORS: what kind `kind` shows with facts `f`, one arm a kind. A word Rust composes in another feature
/// comes from `f`; the dialog's own words are looked up here (`tr`, `tr_counted`) by their English, the keys of the
/// language packs. Pure: the same kind, facts and language give the same spec.
///
/// The row's grammar: Cancel is the quiet ghost and first; the primary owns its kind's severity and is last (the safe
/// copy and the sidecar write the accent; the rotation pair and the export's two questions the warning; Move, Empty
/// and Delete the danger); a row of three adds the safe middle choice, in its kind's row only, so it can never take a
/// press in another kind. The count's colour says what the number is: a deliverable (the accent), a destruction (the
/// danger), neither (the text), a condition the person did not ask for (the warning).
pub(crate) fn spec(kind: ConfirmKind, f: &Facts) -> ConfirmSpec {
    use ui::ConfirmCountTone as Ink;
    use ui::DialogTone as Tone;
    use ConfirmKind as K;
    let cancel = || SpecButton { text: tr("Cancel"), tone: Tone::Quiet, primary: false, enabled: true, answer: ConfirmAnswer::Cancel };
    let alternate = |text| SpecButton { text, tone: Tone::Plain, primary: false, enabled: true, answer: ConfirmAnswer::Alternate };
    let primary = |text, tone, enabled| SpecButton { text, tone, primary: true, enabled, answer: ConfirmAnswer::Primary };
    // A kind of two buttons: Cancel and its primary, which takes a press.
    let two = |text, tone| vec![cancel(), primary(text, tone, true)];
    // A counted kind of the narrow card, whose Enter answers its primary.
    let counted_spec = |count, count_tone, title, body, notices, buttons| ConfirmSpec {
        show_count: true,
        count,
        count_tone,
        title,
        body,
        notices,
        buttons,
        wide: false,
        extra: ui::ConfirmExtra::None,
        enter: ConfirmAnswer::Primary,
        ..ConfirmSpec::default()
    };
    // The kinds whose Enter is not their primary: it cancels.
    let enter_cancels = |s: ConfirmSpec| ConfirmSpec { enter: ConfirmAnswer::Cancel, ..s };
    // THE LIBRARY'S FILE QUESTIONS (`Told::files`): the same four kinds with the same row, colours, card and Enter as
    // the open folder's below; the count, the words, the list and the warning lines are the ones the Library told
    // (over one folder it told the photo view's own words, or none: the kind's own).
    if let (FilesAsked::Library(l), K::CopyPicks | K::MoveRejects | K::EmptyRejected | K::Delete) = (&f.told.files, kind) {
        let or = |told: &SharedString, own: SharedString| if told.is_empty() { own } else { told.clone() };
        let base = ConfirmSpec { list: l.list.clone(), heading: l.heading.clone(), library: true, ..ConfirmSpec::default() };
        return match kind {
            K::CopyPicks => ConfirmSpec {
                extra: ui::ConfirmExtra::CopyOptions,
                places: l.places,
                list: base.list,
                heading: base.heading,
                library: true,
                ..counted_spec(l.count, Ink::Accent, l.title.clone(), l.body.clone(), l.notices.clone(), vec![cancel(), primary(tr("Copy picks"), Tone::Plain, l.enabled)])
            },
            K::MoveRejects => enter_cancels(ConfirmSpec {
                list: base.list,
                library: true,
                ..counted_spec(
                    l.count,
                    Ink::Danger,
                    or(&l.title, tr_counted("rejects → move to ./Rejected", "rejects → move to ./Rejected", l.count)),
                    or(&l.body, tr("Moves the RAW + image out of the folder — reversible (they go to ./Rejected, not the bin).")),
                    l.notices.clone(),
                    vec![cancel(), primary(tr("Move rejects"), Tone::Destructive, l.enabled)],
                )
            }),
            K::EmptyRejected => enter_cancels(ConfirmSpec {
                list: base.list,
                library: true,
                ..counted_spec(
                    l.count,
                    Ink::Danger,
                    l.title.clone(),
                    l.body.clone(),
                    l.notices.clone(),
                    vec![cancel(), primary(or(&l.label, f.told.empty_confirm_label.clone()), Tone::Destructive, l.enabled)],
                )
            }),
            // The delete: the built row of three and the wide card. Over several folders the count of photos leads, as
            // the move's and the empty's, under the heading; else the built dialog without a count.
            _ => ConfirmSpec {
                show_count: !l.plain,
                count: l.count,
                count_tone: Ink::Danger,
                title: l.title.clone(),
                body: l.body.clone(),
                notices: l.notices.clone(),
                buttons: vec![cancel(), alternate(tr("Mark as rejected")), primary(or(&l.label, f.told.delete_confirm_label.clone()), Tone::Destructive, l.enabled)],
                wide: true,
                enter: ConfirmAnswer::Cancel,
                ..base
            },
        };
    }
    match kind {
        // Copy picks: the accent (the safe copy); its body and title follow the content choice and the target count
        // (`support::out_confirm_title` / `out_confirm_body`); off while the Reviewed view holds nothing to copy (rejects
        // only, their switch off), rather than taking a press that copies nothing, and Enter, the copy's second door,
        // follows that switch. Its controls (what to copy, "Include N rejected photos?") stay markup. Its two
        // warning lines, informational and not blocking: a pick still carries a rotation not yet written into the
        // file; the set holds cloud-only files that will download first.
        K::CopyPicks => ConfirmSpec {
            extra: ui::ConfirmExtra::CopyOptions,
            ..counted_spec(
                f.count_out_col1,
                Ink::Accent,
                f.told.out_confirm_title.clone(),
                f.told.out_confirm_body.clone(),
                notices([&f.told.copy_rot_notice, &f.told.copy_cloud_notice]),
                vec![cancel(), primary(tr("Copy picks"), Tone::Plain, f.can_copy)],
            )
        },
        // English keeps "rejects" for every count (language packs, round 2). "RAW + image", not "RAW + JPG" (the
        // owner's hotfix §1F): the move takes the finished-image slot of whatever format the folder holds.
        K::MoveRejects => enter_cancels(counted_spec(
            f.count_rejects,
            Ink::Danger,
            tr_counted("rejects → move to ./Rejected", "rejects → move to ./Rejected", f.count_rejects),
            tr("Moves the RAW + image out of the folder — reversible (they go to ./Rejected, not the bin)."),
            notices([&f.told.move_cloud_notice]),
            two(tr("Move rejects"), Tone::Destructive),
        )),
        // The count of `./Rejected` leads, as the move's does: the operation with the widest reach says how many files
        // go. Its words follow the route (the bin, or for good on a drive without one; `support::empty_words`).
        K::EmptyRejected => enter_cancels(counted_spec(
            f.count_bin,
            Ink::Danger,
            f.told.empty_confirm_title.clone(),
            f.told.empty_confirm_body.clone(),
            Vec::new(),
            two(f.told.empty_confirm_label.clone(), Tone::Destructive),
        )),
        // The rotation pair counts the open folder's turns, or the Library's when its question told them
        // (`Told::rotations`). Over the Library its titles name the folders when two or more hold the turns, and
        // Discard's body names its scope (the owner's pick, 24 November 2026).
        K::DiscardRotations => enter_cancels(counted_spec(
            rotations_count(f),
            Ink::Text,
            match library_folders(f) {
                Some(n) => with_n(tr_counted("manual rotations in {n} folder → discard", "manual rotations in {n} folders → discard", n), n),
                None => tr_counted("manual rotation → discard", "manual rotations → discard", rotations_count(f)),
            },
            match f.told.rotations {
                RotationsAsked::Folder => tr("Removes the manual rotations recorded for this folder — image files are untouched."),
                RotationsAsked::Library { folders, .. } if folders >= 2 => tr("Removes the manual rotations recorded in these folders — image files are untouched."),
                RotationsAsked::Library { .. } => tr("Removes the manual rotations recorded for these photos — image files are untouched."),
            },
            Vec::new(),
            two(tr("Discard rotations"), Tone::Warn),
        )),
        // Its warning line counts FILES (a pair can read both), in Copy and Move's sentence (the owner's answer 10 of
        // the cloud-only round, 28 October 2026).
        K::ApplyRotations => enter_cancels(counted_spec(
            rotations_count(f),
            Ink::Text,
            match library_folders(f) {
                Some(n) => with_n(tr_counted("rotations in {n} folder → write to photos", "rotations in {n} folders → write to photos", n), n),
                None => tr_counted("rotation → write to photos", "rotations → write to photos", rotations_count(f)),
            },
            tr("Writes the rotation into each photo's EXIF (JPGs) or an XMP sidecar (RAW) — pixels untouched, timestamps update."),
            notices([&f.told.apply_cloud_notice]),
            two(tr("Apply rotations"), Tone::Warn),
        )),
        // No count: the body names the photo or the batch, so its magnitude is already said. A row of three: mark as
        // rejected rather than delete (the same folder-scoped identity check as the delete itself).
        K::Delete => ConfirmSpec {
            show_count: false,
            count: 0,
            count_tone: Ink::Accent,
            title: f.told.delete_title.clone(),
            body: f.told.delete_body.clone(),
            notices: Vec::new(),
            buttons: vec![cancel(), alternate(tr("Mark as rejected")), primary(f.told.delete_confirm_label.clone(), Tone::Destructive, true)],
            wide: true,
            extra: ui::ConfirmExtra::None,
            enter: ConfirmAnswer::Cancel,
            ..ConfirmSpec::default()
        },
        // The sidecar catch-up counts the open folder's rated photos, or those of several folders when its asker told
        // them (`Told::sidecars`): its title then names the folders when two or more hold them, after the rotation
        // questions' pattern (the main session's decision, 7 December 2026); the buttons are the same. Over several
        // folders, when folders were left out because their saved review data could not be read, the body ends with the
        // further sentence its asker told saying how many (`Told::sidecars_unread`; the owner, 13 December 2026, answer
        // 2(b) B), after a space as the app's other joined sentences.
        K::WriteSidecars => enter_cancels(counted_spec(
            sidecars_count(f),
            Ink::Accent,
            match f.told.sidecars {
                SidecarsAsked::Folders { folders, .. } if folders >= 2 => with_n(tr_counted("rated photos in {n} folder → write XMP sidecars", "rated photos in {n} folders → write XMP sidecars", folders), folders),
                _ => tr_counted("rated photo → write XMP sidecar", "rated photos → write XMP sidecars", sidecars_count(f)),
            },
            {
                let body = tr("Writes an .xmp sidecar beside each rated photo so Lightroom, Bridge and others can read the star rating. Existing sidecars are updated in place; unrated photos are skipped; the image files are never changed. Turning sync off later leaves these sidecars untouched.");
                match f.told.sidecars {
                    SidecarsAsked::Folders { .. } if !f.told.sidecars_unread.is_empty() => format!("{body} {}", f.told.sidecars_unread).into(),
                    _ => body,
                }
            },
            Vec::new(),
            two(tr("Write sidecars"), Tone::Plain),
        )),
        // Files the export would write already exist: a condition the person did not ask for, the warning. Its body
        // (`platform::overwrite_confirm_body`) says what an overwrite loses and names the way out last, on the export
        // sheet, which is why a Cancel returns there. A row of three: skip the files that exist (nothing on disk
        // changes); Overwrite replaces a deliverable Falcon wrote and can render again.
        K::ExportCollide => ConfirmSpec {
            wide: true,
            ..enter_cancels(counted_spec(
                f.told.web_collide_count,
                Ink::Warn,
                f.told.web_collide_title.clone(),
                f.told.overwrite_confirm_body.clone(),
                Vec::new(),
                vec![cancel(), alternate(tr("Skip existing")), primary(tr("Overwrite"), Tone::Warn, true)],
            ))
        },
        // Cloud-only photos would download first: a condition, the warning, as kind 8's; the count-plus-phrase title
        // (the owner's answer 9 of the cloud-only round, 28 October 2026). The Library's count is of FILES (a photo on
        // this device can need its export record or orientation sidecar from the cloud: the engine's count, handoff 78),
        // so its words say files.
        K::ExportCloud if f.told.export_asker == ExportAsked::Library => enter_cancels(counted_spec(
            f.told.web_cloud_count,
            Ink::Warn,
            tr_counted("file only in the cloud → download, then export", "files only in the cloud → download, then export", f.told.web_cloud_count),
            tr("These files are stored only in the cloud: photos, or the small files that go with them. Exporting downloads them to this computer first."),
            Vec::new(),
            two(tr("Download and export"), Tone::Warn),
        )),
        K::ExportCloud => enter_cancels(counted_spec(
            f.told.web_cloud_count,
            Ink::Warn,
            tr_counted("cloud-only photo → download, then export", "cloud-only photos → download, then export", f.told.web_cloud_count),
            tr("These photos are stored only in the cloud. Exporting them downloads them to this computer first."),
            Vec::new(),
            two(tr("Download and export"), Tone::Warn),
        )),
        // Photos of several folders to reveal: the photos in the accent, the folders named in the title, each folder
        // shown with its photos selected said in the body (no window is promised), the file manager named in both as
        // the reveal row names it; Enter answers Reveal (the
        // main session's words, 7 December 2026, after the owner's "send a notification asking if they really want to
        // open x photos in y folders").
        K::RevealFolders => counted_spec(
            f.told.reveal_question.photos,
            Ink::Accent,
            f.told.reveal_question.title.clone(),
            f.told.reveal_question.body.clone(),
            Vec::new(),
            two(tr("Reveal"), Tone::Plain),
        ),
        K::LeaveFolder => ConfirmSpec {
            title: tr("Leave without saving?"),
            body: tr("Falcon couldn’t read this folder’s review data. If you leave, your changes to ratings, flags, rejects and rotations will be lost."),
            buttons: vec![
                SpecButton { text: tr("Stay"), ..cancel() },
                primary(tr("Leave without saving"), Tone::Destructive, true),
            ],
            enter: ConfirmAnswer::Cancel,
            ..ConfirmSpec::default()
        },
        K::ReviewRotations => {
            let review = &f.told.rotation_review;
            enter_cancels(counted_spec(
                review.photos,
                Ink::Warn,
                tr_counted("pending rotation", "pending rotations", review.photos),
                review.body.clone(),
                review.warnings.clone(),
                two(tr("Turn on and review"), Tone::Warn),
            ))
        }
    }
}

/// The feature's state: what the features have told the dialog, the window's two list models and what the publisher
/// and the step remember. Built once ([`State::new`]) and shared as an `Rc`: the app keeps it in `WindowState` (the
/// writers reach it there, `shared.confirm_dialog`), and the markup's door and answers ([`wire_markup`]) hold a clone.
pub(crate) struct State {
    /// What the features have told the dialog, written only by the commands below (`tell_*`).
    told: RefCell<Told>,
    // THE THREE LIST MODELS (the warning lines, the buttons, the per-folder list), one each for the life of the window, set into it once by [`wire_markup`] and from then on
    // changed row by row (`set_row_data` for a row that differs, `set_vec` only when the length differs). A Slint
    // repeater re-creates every element of its list when the model is replaced or reset, losing a button's hover and
    // pressed state, so a republish between a press and its release would swallow the click; a changed row only
    // updates its element in place (i-slint-core 1.17, `model/repeater.rs`: `row_changed` updates the instance,
    // `reset` clears them all).
    notices: Rc<VecModel<SharedString>>,
    buttons: Rc<VecModel<ui::DialogButton>>,
    list: Rc<VecModel<SharedString>>,
    local: Local,
}

/// What only this feature's door, step and dispatcher remember.
#[derive(Default)]
struct Local {
    /// The spec the window holds now (the window starts with an empty spec: `ConfirmWords`' defaults, no rows). The
    /// dispatcher answers by it: what a person sees is what a press, Escape or Enter answers.
    published: RefCell<ConfirmSpec>,
    /// The kind and facts the last spec was built from (the step's key: what was told is in the facts, so a command
    /// reaches an open dialog in the next step).
    read: RefCell<Option<(ConfirmKind, Facts)>>,
}

impl State {
    pub(crate) fn new() -> Rc<Self> {
        Rc::new(State {
            told: RefCell::new(Told::default()),
            notices: Rc::new(VecModel::default()),
            buttons: Rc::new(VecModel::default()),
            list: Rc::new(VecModel::default()),
            local: Local::default(),
        })
    }

    /// The answer `via` gives on the spec the window holds now: the button's at that place, Cancel for Escape, and for
    /// Enter the answer the spec names ([`ConfirmSpec::enter`]); a button that takes no press refuses (`None`).
    fn answer_to(&self, via: Via) -> Option<ConfirmAnswer> {
        let spec = self.local.published.borrow();
        let button = match via {
            Via::Escape => return Some(ConfirmAnswer::Cancel),
            Via::Button(i) => spec.buttons.get(i),
            Via::Enter => spec.buttons.iter().find(|b| b.answer == spec.enter),
        };
        button.filter(|b| b.enabled).map(|b| b.answer)
    }
}

/// THE COMMANDS: each writes what one writer tells the dialog, at the moment it composed it, and nothing else. An open
/// dialog shows it in the next live step ([`step`]: its key holds what was told); a closed one reads it at its next
/// open ([`ask`]).
impl State {
    fn tell(&self, write: impl FnOnce(&mut Told)) {
        write(&mut self.told.borrow_mut());
    }
    /// The copy's title and body (the Review selection's output pass).
    pub(crate) fn tell_copy(&self, title: impl Into<SharedString>, body: impl Into<SharedString>) {
        self.tell(|t| (t.out_confirm_title, t.out_confirm_body) = (title.into(), body.into()));
    }
    /// The copy's two warning lines, over the copy's own target set (the same pass; "" hides a line).
    pub(crate) fn tell_copy_notices(&self, rot_notice: impl Into<SharedString>, cloud_notice: impl Into<SharedString>) {
        self.tell(|t| (t.copy_rot_notice, t.copy_cloud_notice) = (rot_notice.into(), cloud_notice.into()));
    }
    /// The move's cloud line (the Review selection's counts).
    pub(crate) fn tell_move(&self, cloud_notice: impl Into<SharedString>) {
        self.tell(|t| t.move_cloud_notice = cloud_notice.into());
    }
    /// The empty's words for its route (the open folder's asking, and the app's start-up): its scope is the open
    /// folder's.
    pub(crate) fn tell_empty(&self, title: impl Into<SharedString>, body: impl Into<SharedString>, label: impl Into<SharedString>) {
        self.tell(|t| (t.empty_confirm_title, t.empty_confirm_body, t.empty_confirm_label, t.files) = (title.into(), body.into(), label.into(), FilesAsked::Folder));
    }
    /// The open folder's copy and move (the markup's asking, [`wire_markup`]): their scope is the open folder's.
    pub(crate) fn tell_folder_files(&self) {
        self.tell(|t| t.files = FilesAsked::Folder);
    }
    /// The Library's file question (`library_file_ops.rs`): everything its dialog says, over every folder it touches.
    pub(crate) fn tell_library_files(&self, said: LibraryFiles) {
        self.tell(|t| t.files = FilesAsked::Library(said));
    }
    /// The empty's title alone, beside the count of `./Rejected` the tick probes (the delete feature's step).
    pub(crate) fn tell_empty_title(&self, title: impl Into<SharedString>) {
        self.tell(|t| t.empty_confirm_title = title.into());
    }
    /// The delete's words, one photo or a selection (each open of the open folder's delete): its scope is the open
    /// folder's.
    pub(crate) fn tell_delete(&self, title: impl Into<SharedString>, body: impl Into<SharedString>, label: impl Into<SharedString>) {
        self.tell(|t| (t.delete_title, t.delete_body, t.delete_confirm_label, t.files) = (title.into(), body.into(), label.into(), FilesAsked::Folder));
    }
    /// The delete's button label alone, in the platform's words (the app's start-up).
    pub(crate) fn tell_delete_label(&self, label: impl Into<SharedString>) {
        self.tell(|t| t.delete_confirm_label = label.into());
    }
    /// The apply's cloud line (the open folder's asking: its scope is the open folder's).
    pub(crate) fn tell_apply(&self, cloud_notice: impl Into<SharedString>) {
        self.tell(|t| (t.apply_cloud_notice, t.rotations) = (cloud_notice.into(), RotationsAsked::Folder));
    }
    /// The open folder's Discard (the markup's asking, [`wire_markup`]): its scope is the open folder's.
    pub(crate) fn tell_folder_rotations(&self) {
        self.tell(|t| t.rotations = RotationsAsked::Folder);
    }

    pub(crate) fn tell_rotation_review(&self, review: RotationReview) {
        self.tell(|t| t.rotation_review = review);
    }
    /// The open folder's sidecar catch-up (`xmp_catch_up.rs`, the photo view on one folder): the window's `count-rated`.
    pub(crate) fn tell_folder_sidecars(&self) {
        self.tell(|t| (t.sidecars, t.sidecars_unread) = (SidecarsAsked::Folder, SharedString::new()));
    }
    /// The sidecar catch-up over several folders (`xmp_catch_up.rs`): its rated photos, the folders holding them, and
    /// the sentence for the folders left out because their saved review data could not be read ("" for none).
    pub(crate) fn tell_folders_sidecars(&self, photos: i32, folders: i32, unread: impl Into<SharedString>) {
        self.tell(|t| (t.sidecars, t.sidecars_unread) = (SidecarsAsked::Folders { photos, folders }, unread.into()));
    }
    /// The Library's question over its counted plan (`library_rotations.rs`): its photos, the folders holding them and,
    /// for Apply, the cloud line ("" for none, and for Discard).
    pub(crate) fn tell_library_rotations(&self, photos: i32, folders: i32, cloud_notice: impl Into<SharedString>) {
        self.tell(|t| (t.rotations, t.apply_cloud_notice) = (RotationsAsked::Library { photos, folders }, cloud_notice.into()));
    }
    /// The export's collision question: how many files exist and the words beside that number (the pre-run scan).
    pub(crate) fn tell_collide(&self, count: i32, title: impl Into<SharedString>) {
        self.tell(|t| (t.web_collide_count, t.web_collide_title, t.export_asker) = (count, title.into(), ExportAsked::Folder));
    }
    /// The export's cloud question: how many photos would download first.
    pub(crate) fn tell_cloud(&self, count: i32) {
        self.tell(|t| (t.web_cloud_count, t.export_asker) = (count, ExportAsked::Folder));
    }
    /// The Library's collision question (`library_export.rs`): the files that exist over every destination folder,
    /// and the words beside that number for the place chosen.
    pub(crate) fn tell_library_collide(&self, count: i32, title: impl Into<SharedString>) {
        self.tell(|t| (t.web_collide_count, t.web_collide_title, t.export_asker) = (count, title.into(), ExportAsked::Library));
    }
    /// The Library's cloud question: the photos that would download first, over the whole set.
    pub(crate) fn tell_library_cloud(&self, count: i32) {
        self.tell(|t| (t.web_cloud_count, t.export_asker) = (count, ExportAsked::Library));
    }
    /// The collision question's body, in the platform's words (the app's start-up).
    pub(crate) fn tell_overwrite(&self, body: impl Into<SharedString>) {
        self.tell(|t| t.overwrite_confirm_body = body.into());
    }
    /// The reveal's question: the photos, and its title and body (`clipboard::reveal_words`).
    pub(crate) fn tell_reveal(&self, photos: i32, title: impl Into<SharedString>, body: impl Into<SharedString>) {
        self.tell(|t| t.reveal_question = RevealAsked { photos, title: title.into(), body: body.into() });
    }
}

/// What the rows read of the state (`confirm_dialog_tests.rs`, and the rows of the features that tell it): the spec the
/// publisher remembers, the two models, and what the dialog has been told.
#[cfg(test)]
impl State {
    pub(crate) fn told(&self) -> Told {
        self.told.borrow().clone()
    }
    pub(crate) fn published(&self) -> std::cell::Ref<'_, ConfirmSpec> {
        self.local.published.borrow()
    }
    pub(crate) fn notices_model(&self) -> &VecModel<SharedString> {
        &self.notices
    }
    pub(crate) fn buttons_model(&self) -> &VecModel<ui::DialogButton> {
        &self.buttons
    }
}

/// What a publish wrote: whether `confirm-words` was set, how many list rows were changed in place and how many lists
/// were replaced (a length changed). All zero: nothing was written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Writes {
    pub words: bool,
    pub rows: usize,
    pub lists: usize,
}

impl std::ops::AddAssign for Writes {
    fn add_assign(&mut self, o: Writes) {
        self.words |= o.words;
        self.rows += o.rows;
        self.lists += o.lists;
    }
}

fn words(s: &ConfirmSpec) -> ui::ConfirmWords {
    ui::ConfirmWords {
        show_count: s.show_count,
        count: s.count,
        count_tone: s.count_tone,
        title: s.title.clone(),
        body: s.body.clone(),
        wide: s.wide,
        extra: s.extra,
        heading: s.heading.clone(),
        places: s.places,
        library: s.library,
    }
}

fn dialog_button(b: &SpecButton) -> ui::DialogButton {
    ui::DialogButton { text: b.text.clone(), tone: b.tone, primary: b.primary, enabled: b.enabled, ..Default::default() }
}

/// `model` from the rows `last` gave it to the rows `next` gives: replaced when the length differs, otherwise only the
/// rows that differ, each in place.
fn sync_rows<S: PartialEq, T: Clone + 'static>(model: &VecModel<T>, last: &[S], next: &[S], row: impl Fn(&S) -> T) -> Writes {
    if last.len() != next.len() {
        model.set_vec(next.iter().map(&row).collect::<Vec<T>>());
        return Writes { lists: 1, ..Writes::default() };
    }
    let mut rows = 0;
    for (i, (a, b)) in last.iter().zip(next).enumerate() {
        if a != b {
            model.set_row_data(i, row(b));
            rows += 1;
        }
    }
    Writes { rows, ..Writes::default() }
}

/// THE PUBLISHER: writes `spec` into the window, only what differs from the last spec published. `confirm-words` is
/// written only when one of its fields differs: every binding that reads any field of a struct property re-runs on
/// any write of it.
pub(crate) fn publish(state: &State, app: &MainWindow, spec: &ConfirmSpec) -> Writes {
    let mut last = state.local.published.borrow_mut();
    let mut w = Writes::default();
    let next_words = words(spec);
    if words(&last) != next_words {
        app.set_confirm_words(next_words);
        w.words = true;
    }
    w += sync_rows(&state.notices, &last.notices, &spec.notices, SharedString::clone);
    w += sync_rows(&state.buttons, &last.buttons, &spec.buttons, dialog_button);
    w += sync_rows(&state.list, &last.list, &spec.list, SharedString::clone);
    *last = spec.clone();
    w
}

/// Builds kind's spec from `facts`, publishes it and remembers what it was built from.
fn build_and_publish(state: &State, app: &MainWindow, kind: ConfirmKind, facts: Facts) -> Writes {
    let w = publish(state, app, &spec(kind, &facts));
    *state.local.read.borrow_mut() = Some((kind, facts));
    w
}

/// A Library count can finish while Leave is open. Retire its held open before
/// publishing the next question, or on the first tick after a bare close.
/// An explicit answer already took the key before calling the folder handler.
fn stay_if_displaced(app: &MainWindow, state: &State) {
    if matches!(&*state.local.read.borrow(), Some((ConfirmKind::LeaveFolder, _))) {
        state.local.read.take();
        app.invoke_leave_folder_answer(false);
    }
}

/// THE ONE DOOR: opens the confirm dialog of `kind`. The spec is published BEFORE the kind is set, in the same
/// synchronous call, so the first frame that draws the dialog has its words.
pub(crate) fn ask(app: &MainWindow, state: &State, kind: ConfirmKind) {
    if kind != ConfirmKind::LeaveFolder { stay_if_displaced(app, state); }
    build_and_publish(state, app, kind, Facts::read(app, state));
    app.set_confirm_kind(kind as i32);
}

/// What one live step did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stepped {
    /// The dialog is closed. No window facts are read beyond `confirm-kind`.
    Closed,
    /// Open with the kind and facts of the last build: nothing was built or written.
    Same,
    /// Open with another kind or other facts: the spec was built and published.
    Published(Writes),
}

/// THE LIVE STEP's work, on the window and this feature's state.
pub(crate) fn step(app: &MainWindow, state: &State) -> Stepped {
    let Some(kind) = ConfirmKind::from_raw(app.get_confirm_kind()) else {
        stay_if_displaced(app, state);
        return Stepped::Closed;
    };
    let facts = Facts::read(app, state);
    if matches!(&*state.local.read.borrow(), Some((k, f)) if *k == kind && *f == facts) {
        return Stepped::Same;
    }
    Stepped::Published(build_and_publish(state, app, kind, facts))
}

/// How an answer reached the dialog: a press on the button at that place in its row, Escape, or Enter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Via {
    Button(usize),
    Escape,
    Enter,
}

impl Via {
    /// What the window's `confirm-answer(int)` carries: a button's place, or one of the two numbers `ConfirmVia`
    /// (`modal_host.slint`) names for Escape and Enter; `None` for any other number.
    pub(crate) fn from_raw(app: &MainWindow, raw: i32) -> Option<Via> {
        let named = app.global::<ui::ConfirmVia>();
        if raw == named.get_escape() {
            Some(Via::Escape)
        } else if raw == named.get_enter() {
            Some(Via::Enter)
        } else {
            usize::try_from(raw).ok().map(Via::Button)
        }
    }
}

/// THE ONE DISPATCHER: what an answer does. The kind is the window's (`confirm-kind`; closed, nothing happens); the
/// answer is the one the published spec gives ([`State::answer_to`]: a button that takes no press refuses a press and
/// Enter alike); ONE match performs it by calling the window's own callbacks, in the order the markup's arms called
/// them before this slice. Each primary's and the delete's middle choice's callback closes the dialog itself (a refused
/// start may leave it open), except where an arm below closes it first: the export's two questions (the order trap
/// below), the reveal's question and the leave question, which close before either button's callback. A
/// close is `confirm-kind = 0`, as everywhere.
///
/// THE ORDER TRAP: the export's Overwrite and Skip existing close kind 8 BEFORE their callback, which may raise kind 9
/// (the cloud question) through the door: the close must not take kind 9 down, and the press that answered kind 8 must
/// not answer kind 9. Download and export closes kind 9 before its callback too.
pub(crate) fn answer(app: &MainWindow, state: &State, via: Via) {
    let Some(kind) = ConfirmKind::from_raw(app.get_confirm_kind()) else { return };
    let Some(answer) = state.answer_to(via) else { return };
    use ConfirmAnswer as A;
    use ConfirmKind as K;
    let close = || app.set_confirm_kind(0);
    // Copied out: a callback below may tell the dialog something new.
    let (rotations, export, library_files) = { let told = state.told.borrow(); (told.rotations, told.export_asker, matches!(told.files, FilesAsked::Library(_))) };
    // The export's two questions answer their asker: the photo view's run (its own callbacks), or the Library's
    // (`library-export-answer`, the answer's number: 0 kind 8's Cancel, 1 its Skip existing, 2 its Overwrite, 3 kind 9's
    // Cancel, 4 its Download and export).
    let library = export == ExportAsked::Library;
    match (kind, answer) {
        // The export's two questions: a Cancel (the button, Escape, Enter) also drops the parked run, which only the
        // dialog holds, and returns to the export sheet: the body's advice points at a control there, and the sheet
        // closed on the way into the dialog.
        (K::ExportCollide, A::Cancel) => {
            if library { app.invoke_library_export_answer(0) } else { app.invoke_export_collide_cancel() }
            app.set_export_open(true);
            close();
        }
        (K::ExportCloud, A::Cancel) => {
            if library { app.invoke_library_export_answer(3) } else { app.invoke_export_cloud_cancel() }
            app.set_export_open(true);
            close();
        }
        // The Library's file questions answer their asker (`library-files-answer`, the answer's number: 0 Cancel, 1 the
        // delete's "Mark as rejected", 2 the primary button), which closes the dialog itself after a primary or the
        // middle choice, as the open folder's callbacks do.
        (K::CopyPicks | K::MoveRejects | K::EmptyRejected | K::Delete, A::Cancel) if library_files => {
            app.invoke_library_files_answer(0);
            close();
        }
        (K::CopyPicks | K::MoveRejects | K::EmptyRejected | K::Delete, A::Primary) if library_files => app.invoke_library_files_answer(2),
        (K::Delete, A::Alternate) if library_files => app.invoke_library_files_answer(1),
        // The reveal's question answers the reveal (`reveal-folders-answer`): a Cancel drops the photos it held, Reveal
        // asks the file manager once for each folder; the dialog closes first either way.
        (K::RevealFolders, A::Cancel) => {
            close();
            app.invoke_reveal_folders_answer(false);
        }
        (K::RevealFolders, A::Primary) => {
            close();
            app.invoke_reveal_folders_answer(true);
        }
        (K::LeaveFolder, answer) => {
            state.local.read.take();
            close();
            app.invoke_leave_folder_answer(answer == A::Primary);
        }
        (K::ReviewRotations, A::Cancel | A::Primary) => {
            close();
            app.invoke_rotation_review_answer(answer == A::Primary);
        }
        // Every other kind's Cancel dismisses to what is behind it.
        (_, A::Cancel) => close(),
        (K::CopyPicks, A::Primary) => app.invoke_copy_picks(app.get_copy_content()),
        (K::MoveRejects, A::Primary) => app.invoke_move_rejects(),
        (K::EmptyRejected, A::Primary) => app.invoke_empty_rejected(),
        // The rotation pair answers its asker: the open folder's run, or the Library's (`library-rotations-answer`).
        (K::DiscardRotations, A::Primary) => match rotations {
            RotationsAsked::Folder => app.invoke_discard_rotations(),
            RotationsAsked::Library { .. } => app.invoke_library_rotations_answer(false),
        },
        (K::ApplyRotations, A::Primary) => match rotations {
            RotationsAsked::Folder => app.invoke_apply_rotations(),
            RotationsAsked::Library { .. } => app.invoke_library_rotations_answer(true),
        },
        (K::Delete, A::Primary) => app.invoke_delete_recycle(),
        (K::WriteSidecars, A::Primary) => app.invoke_xmp_backfill_confirm(),
        (K::Delete, A::Alternate) => app.invoke_delete_flag_reject(),
        (K::ExportCollide, A::Alternate) => {
            close();
            if library { app.invoke_library_export_answer(1) } else { app.invoke_export_collide_skip() }
        }
        (K::ExportCollide, A::Primary) => {
            close();
            if library { app.invoke_library_export_answer(2) } else { app.invoke_export_collide_overwrite() }
        }
        (K::ExportCloud, A::Primary) => {
            close();
            if library { app.invoke_library_export_answer(4) } else { app.invoke_export_cloud_go() }
        }
        // No other kind's row holds a middle choice.
        (K::CopyPicks | K::MoveRejects | K::EmptyRejected | K::DiscardRotations | K::ApplyRotations | K::WriteSidecars | K::ExportCloud | K::RevealFolders | K::ReviewRotations, A::Alternate) => {}
    }
}

thread_local! {
    /// The state [`wire_markup`] wired last on this thread (one window a thread): [`wired`].
    static WIRED: RefCell<std::rc::Weak<State>> = const { RefCell::new(std::rc::Weak::new()) };
}

/// The confirm dialog's state of this thread's window, for a feature that asks it a question with only the window in
/// hand (the reveal's question, `clipboard::reveal_photos`, from a menu row or the Mac's menu bar); `None` before
/// [`wire_markup`] ran.
pub(crate) fn wired() -> Option<Rc<State>> {
    WIRED.with(|w| w.borrow().upgrade())
}

/// Sets the window's three list models (once) and what its markup calls: `confirm-ask(kind)` opens through [`ask`],
/// `confirm-answer(n)` (a press, Escape, Enter) answers through [`answer`]. The app calls it through
/// `confirm_dialog::wire`; the test rig and the picture lanes call it with a state of their own, so the markup's opens
/// and answers work there as in the app.
pub(crate) fn wire_markup(app: &MainWindow, state: Rc<State>) {
    WIRED.with(|w| *w.borrow_mut() = Rc::downgrade(&state));
    app.set_confirm_notices(slint::ModelRc::from(state.notices.clone()));
    app.set_confirm_buttons(slint::ModelRc::from(state.buttons.clone()));
    app.set_confirm_list(slint::ModelRc::from(state.list.clone()));
    let aw = app.as_weak();
    let door = state.clone();
    app.on_confirm_ask(move |raw| {
        let Some(a) = aw.upgrade() else { return };
        if let Some(kind) = ConfirmKind::from_raw(raw) {
            // The markup asks Discard rotations only in the photo view (over the Library the panel asks Rust,
            // `library-rotations-ask`): the open folder's.
            if kind == ConfirmKind::DiscardRotations {
                door.tell_folder_rotations();
            }
            // The markup asks the copy and the move only in the photo view (over the Library the panel asks Rust,
            // `library-files-ask`): the open folder's.
            if matches!(kind, ConfirmKind::CopyPicks | ConfirmKind::MoveRejects) {
                door.tell_folder_files();
            }
            ask(&a, &door, kind);
        }
    });
    let aw = app.as_weak();
    app.on_confirm_answer(move |raw| {
        let Some(a) = aw.upgrade() else { return };
        if let Some(via) = Via::from_raw(&a, raw) {
            answer(&a, &state, via);
        }
    });
}

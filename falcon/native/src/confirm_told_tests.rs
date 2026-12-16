//! What the app's features tell the confirm dialog (`confirm_dialog::Told`, the clean-up's step 1.5 (c)): each command
//! reaches an open dialog in the next live step and touches nothing else; a closed dialog's step still reads one
//! property, and its next open shows what it was told; with nothing told, the dialog reads the bytes the window's
//! property defaults gave it before the facts left the window.

use slint::{Model, SharedString};

use i_slint_core::properties::PropertyTracker;

use super::*;
use crate::test_rig::{boot, confirm_state, flush};

/// What the window holds of the published spec: the count, title and body, the warning lines and the buttons' words.
#[derive(Debug, PartialEq)]
struct Shown {
    count: i32,
    title: SharedString,
    body: SharedString,
    notices: Vec<SharedString>,
    buttons: Vec<SharedString>,
}

fn shown(app: &MainWindow) -> Shown {
    let w = app.get_confirm_words();
    Shown {
        count: w.count,
        title: w.title,
        body: w.body,
        notices: app.get_confirm_notices().iter().collect(),
        buttons: app.get_confirm_buttons().iter().map(|b| b.text).collect(),
    }
}

/// One command: the kind it is read by, the command, and what the open dialog must show after it.
struct Case {
    name: &'static str,
    kind: ConfirmKind,
    tell: fn(&State),
    after: fn(&mut Shown),
}

fn s(text: &str) -> SharedString {
    text.into()
}

fn cases() -> Vec<Case> {
    vec![
        Case { name: "tell_copy", kind: ConfirmKind::CopyPicks, tell: |t| t.tell_copy("3 picks told", "the copy's body told"), after: |w| (w.title, w.body) = (s("3 picks told"), s("the copy's body told")) },
        Case { name: "tell_copy_notices", kind: ConfirmKind::CopyPicks, tell: |t| t.tell_copy_notices("a rotation line", "a cloud line"), after: |w| w.notices = vec![s("a rotation line"), s("a cloud line")] },
        Case { name: "tell_move", kind: ConfirmKind::MoveRejects, tell: |t| t.tell_move("the move's cloud line"), after: |w| w.notices = vec![s("the move's cloud line")] },
        Case {
            name: "tell_empty",
            kind: ConfirmKind::EmptyRejected,
            tell: |t| t.tell_empty("files told", "the empty's body told", "Empty told"),
            after: |w| (w.title, w.body, w.buttons[1]) = (s("files told"), s("the empty's body told"), s("Empty told")),
        },
        Case { name: "tell_empty_title", kind: ConfirmKind::EmptyRejected, tell: |t| t.tell_empty_title("files, the count's title"), after: |w| w.title = s("files, the count's title") },
        Case {
            name: "tell_delete",
            kind: ConfirmKind::Delete,
            tell: |t| t.tell_delete("Delete 2 photos?", "two photos go", "Delete told"),
            after: |w| (w.title, w.body, w.buttons[2]) = (s("Delete 2 photos?"), s("two photos go"), s("Delete told")),
        },
        Case { name: "tell_delete_label", kind: ConfirmKind::Delete, tell: |t| t.tell_delete_label("Move to the Trash told"), after: |w| w.buttons[2] = s("Move to the Trash told") },
        Case { name: "tell_apply", kind: ConfirmKind::ApplyRotations, tell: |t| t.tell_apply("the apply's cloud line"), after: |w| w.notices = vec![s("the apply's cloud line")] },
        Case { name: "tell_collide", kind: ConfirmKind::ExportCollide, tell: |t| t.tell_collide(7, "of 9 already exist"), after: |w| (w.count, w.title) = (7, s("of 9 already exist")) },
        Case { name: "tell_cloud", kind: ConfirmKind::ExportCloud, tell: |t| t.tell_cloud(4), after: |w| (w.count, w.title) = (4, s("cloud-only photos → download, then export")) },
        Case { name: "tell_overwrite", kind: ConfirmKind::ExportCollide, tell: |t| t.tell_overwrite("the overwrite's body told"), after: |w| w.body = s("the overwrite's body told") },
    ]
}

/// EACH COMMAND REACHES THE OPEN DIALOG IN THE NEXT STEP, and writes nothing else: with the dialog open on the kind
/// that reads it, a command leaves the window as it was (the window learns it only from the step), and the next live
/// step publishes the spec with what was told, every other word as before.
///
/// FALSIFIER: drop what was told from the step's key (`step` compares the facts without `told`): the step says `Same`
/// and the dialog keeps the stale words, for every command.
#[test]
fn each_command_reaches_the_open_dialog_in_the_next_step() {
    let mut faults = Vec::new();
    for case in cases() {
        let app = boot(1200.0, 800.0);
        let state = confirm_state();
        app.set_count_rejects(2);
        app.set_count_bin(3);
        app.set_count_rotated(2);
        state.tell_collide(1, "of 5 already exist");
        state.tell_cloud(1);
        crate::test_rig::ask_confirm(&app, case.kind);
        flush();
        let before = shown(&app);
        (case.tell)(&state);
        if shown(&app) != before {
            faults.push(format!("{}: the command wrote the window itself", case.name));
        }
        if !matches!(step(&app, &state), Stepped::Published(_)) {
            faults.push(format!("{}: the next step did not republish", case.name));
        }
        flush();
        let mut want = before;
        (case.after)(&mut want);
        let got = shown(&app);
        if got != want {
            faults.push(format!("{}: the open dialog shows {got:?}, not {want:?}", case.name));
        }
        if step(&app, &state) != Stepped::Same {
            faults.push(format!("{}: a second step with nothing new told built again", case.name));
        }
        app.set_confirm_kind(0);
    }
    assert_eq!(cases().len(), 11, "premise: every command has its case");
    assert!(faults.is_empty(), "{} fault(s):\n{}", faults.len(), faults.join("\n"));
}

/// A CLOSED DIALOG'S STEP STILL READS ONE PROPERTY, whatever it is told: run inside a property tracker, neither the
/// commands nor a change of a count the dialog reads dirty it, the kind does; the closed step builds and publishes
/// nothing; and the next open shows what was told while it was closed.
///
/// FALSIFIER: read the facts before the closed check in `step` (the count's change dirties the tracker, and a spec is
/// built while closed).
#[test]
fn a_closed_dialogs_step_reads_one_property_and_its_next_open_shows_what_was_told() {
    let app = boot(1200.0, 800.0);
    let state = confirm_state();
    let tracker = Box::pin(PropertyTracker::<false, ()>::default());
    let stepped = tracker.as_ref().evaluate(|| step(&app, &state));
    assert_eq!(stepped, Stepped::Closed);
    state.tell_delete("Delete 3 photos?", "three photos go", "Delete told");
    state.tell_collide(5, "of 8 already exist");
    state.tell_copy_notices("a rotation line", "");
    app.set_count_rotated(6);
    assert!(!tracker.is_dirty(), "a closed step read none of the facts");
    assert_eq!(*state.published(), ConfirmSpec::default(), "and built nothing");
    crate::test_rig::ask_confirm(&app, ConfirmKind::Delete);
    assert!(tracker.is_dirty(), "it read the kind");
    flush();
    let w = shown(&app);
    assert_eq!((w.title.as_str(), w.body.as_str(), w.buttons[2].as_str()), ("Delete 3 photos?", "three photos go", "Delete told"), "the open shows what was told while closed");
}

/// WITH NOTHING TOLD, THE DIALOG READS THE WINDOWS BYTES its window properties' defaults gave it (what a test rig or a
/// picture lane draws, and what the app holds before its start-up tells the platform's words): the empty's title, body
/// and button, the delete's title and button, the collision question's body and the copy's title, against the same
/// platform composers and table that `main.rs::windows_strings_unchanged` pins byte for byte.
///
/// FALSIFIER: change one byte of a default in `Told::default()` (its kind's words differ here).
#[cfg(windows)]
#[test]
fn with_nothing_told_the_dialog_reads_the_windows_defaults() {
    use crate::platform;
    let app = boot(1200.0, 800.0);
    app.set_count_bin(2);
    let open = |kind| {
        app.set_confirm_kind(0);
        crate::test_rig::ask_confirm(&app, kind);
        flush();
        shown(&app)
    };
    let empty = open(ConfirmKind::EmptyRejected);
    assert_eq!(empty.title, platform::empty_confirm_title(0).as_str());
    assert_eq!(empty.body, platform::empty_rejected_confirm_body().as_str());
    assert_eq!(empty.buttons[1], platform::PLATFORM.empty_to_trash);
    let delete = open(ConfirmKind::Delete);
    assert_eq!(delete.title, "Delete photo?");
    assert_eq!(delete.body, "", "the delete's body is told at each open");
    assert_eq!(delete.buttons[2], platform::PLATFORM.move_to_trash);
    let collide = open(ConfirmKind::ExportCollide);
    assert_eq!(collide.body, platform::overwrite_confirm_body().as_str());
    let copy = open(ConfirmKind::CopyPicks);
    assert_eq!(copy.title, "picks → copy to ./Picks");
    assert_eq!(copy.body, "");
    app.set_confirm_kind(0);
}

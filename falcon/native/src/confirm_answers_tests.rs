//! The confirm dialog's answers and its notices' place, as a person meets them: every kind's every button, Escape and
//! Enter, pressed with real events in the window, and what each one called and wrote, in order; the copy's Copy, off
//! while nothing can be copied, refusing a click and Enter; the warning lines under the body for none, one and two of
//! them. Answers follow the original markup's chains at BASE (`c05c8953`). The notices' places
//! are recorded with the app's bundled Inter.

use std::cell::RefCell;
use std::rc::Rc;

use falcon_ui as ui;
use slint::platform::Key;
use slint::ComponentHandle;

use super::*;
use crate::test_rig::{boot, click, confirm_state, find, hover, key, rect, E};

// ── The window and what it calls ─────────────────────────────────────────────────────────────────────────────────

/// What the answers called, in order: each root callback's name with the `confirm-kind` and `export-open` the window
/// held at that moment (so a close or the sheet's return written before or after a call shows), and copy's argument.
type Log = Rc<RefCell<Vec<String>>>;

/// The window (`boot`) with a recorder on every root callback an answer of the confirm dialog calls. Overwrite and Skip
/// existing raise the export's cloud question through the door, as Rust's `ask_cloud` does when the run holds
/// cloud-only photos, so a row sees whether the click that answered kind 8 also answers kind 9.
fn rig() -> (MainWindow, Log) {
    let app = boot(1200.0, 800.0);
    let log: Log = Rc::default();
    let note = |name: &'static str| {
        let (log, a) = (log.clone(), app.as_weak());
        move || {
            let a = a.upgrade().expect("the window");
            log.borrow_mut().push(format!("{name} (kind {}, sheet {})", a.get_confirm_kind(), a.get_export_open()));
        }
    };
    app.on_copy_picks({
        let (n, log) = (note("copy-picks"), log.clone());
        move |content| {
            n();
            log.borrow_mut().push(format!("  content {content}"));
        }
    });
    app.on_move_rejects(note("move-rejects"));
    app.on_empty_rejected(note("empty-rejected"));
    app.on_discard_rotations(note("discard-rotations"));
    app.on_apply_rotations(note("apply-rotations"));
    app.on_rotation_review_answer({
        let yes = note("turn-on-and-review");
        let no = note("cancel-review");
        move |on| if on { yes() } else { no() }
    });
    app.on_delete_recycle(note("delete-recycle"));
    app.on_delete_flag_reject(note("delete-flag-reject"));
    app.on_xmp_backfill_confirm(note("xmp-backfill-confirm"));
    app.on_export_cloud_go(note("export-cloud-go"));
    app.on_export_cloud_cancel(note("export-cloud-cancel"));
    app.on_export_collide_cancel(note("export-collide-cancel"));
    let raises = |name: &'static str| {
        let (n, a) = (note(name), app.as_weak());
        move || {
            n();
            a.upgrade().expect("the window").invoke_confirm_ask(ConfirmKind::ExportCloud as i32);
        }
    };
    app.on_reveal_folders_answer({
        let (log, a) = (log.clone(), app.as_weak());
        move |reveal| {
            let a = a.upgrade().expect("the window");
            log.borrow_mut().push(format!("reveal-folders-answer {reveal} (kind {}, sheet {})", a.get_confirm_kind(), a.get_export_open()));
        }
    });
    app.on_leave_folder_answer({
        let (stay, leave) = (note("stay"), note("leave"));
        move |confirmed| if confirmed { leave() } else { stay() }
    });
    app.on_export_collide_skip(raises("export-collide-skip"));
    app.on_export_collide_overwrite(raises("export-collide-overwrite"));
    (app, log)
}

/// Facts every kind can open with (counts above 1, words for the kinds whose words Rust composes elsewhere, told to
/// the rig's confirm dialog through its commands), and no warning line.
fn facts(app: &MainWindow, copyable: i32) {
    app.set_count_out_col1(copyable);
    app.set_count_rejects(2);
    app.set_count_bin(4);
    app.set_count_rotated(2);
    app.set_count_rated(5);
    let told = confirm_state();
    told.tell_collide(2, "of 5 already exist");
    told.tell_cloud(3);
    told.tell_copy("picks → copy to ./Picks", "Copies the picks.");
    told.tell_empty("rejected files → Recycle Bin", "Moves ./Rejected to the bin.", "Empty to Bin");
    told.tell_delete("Delete this photo?", "IMG_0001 goes to the bin.", "Delete");
    told.tell_copy_notices("", "");
    told.tell_move("");
    told.tell_apply("");
    let (title, body) = crate::clipboard::reveal_words(2, "Explorer");
    told.tell_reveal(3, title, body);
    app.set_copy_content(2);
}

/// Opens `kind` through the door with the sheet closed (as the export leaves it), the layout solved.
fn open(app: &MainWindow, kind: ConfirmKind) {
    app.set_confirm_kind(0);
    app.set_export_open(false);
    crate::test_rig::frame(app);
    app.invoke_confirm_ask(kind as i32);
    hover(app, 1.0, 790.0); // a layout pass, the pointer far from the card
}

fn buttons(app: &MainWindow) -> Vec<E> {
    find(app, "MainWindow::cfhost / DialogButtons::btn")
}

/// One way of answering: a press on the button at that place in the row, Escape, or Enter.
#[derive(Clone, Copy, Debug)]
enum Door {
    Press(usize),
    Escape,
    Enter,
}

fn answer(app: &MainWindow, door: Door) {
    match door {
        Door::Press(i) => {
            let b = buttons(app);
            let e = b.get(i).unwrap_or_else(|| panic!("button {i} of {} is mounted", b.len()));
            let (x, y, w, h) = rect(e);
            hover(app, x + w / 2.0, y + h / 2.0);
            click(app, x + w / 2.0, y + h / 2.0);
        }
        Door::Escape => key(app, Key::Escape),
        Door::Enter => key(app, Key::Return),
    }
}

/// Opens `kind`, answers it through `door`, and gives what was called and how the window was left.
fn run(app: &MainWindow, log: &Log, name: &str, kind: ConfirmKind, door: Door) -> String {
    open(app, kind);
    log.borrow_mut().clear();
    answer(app, door);
    let calls = log.borrow().join("; ");
    format!("{name} {door:?}: [{calls}] then kind {}, sheet {}", app.get_confirm_kind(), app.get_export_open())
}

/// THE ANSWERS AS AT BASE: every kind's every button, Escape and Enter, pressed with real events, call the same root
/// callbacks in the same order with the same close and the same return to the export sheet around them, as they did
/// when the markup answered each kind itself; the copy's Copy, off while nothing can be copied, takes neither a click
/// nor Enter; the export's Overwrite and Skip existing close kind 8 BEFORE their callback raises kind 9, so the same
/// click neither closes kind 9 nor answers it.
///
/// FALSIFIER (the order trap): in the dispatcher, call `export-collide-overwrite` before the close (the row "k8
/// Press(2)" reads the call with kind 8 and leaves the dialog closed); give kind 2 Enter as its primary (the row "k2
/// Enter" moves the rejects).
#[test]
fn every_answer_calls_what_it_called_at_base() {
    let (app, log) = rig();
    let mut got = Vec::new();
    facts(&app, 3);
    for kind in ConfirmKind::ALL {
        open(&app, kind);
        let n = buttons(&app).len();
        let name = format!("k{}", kind as i32);
        // The keys first: a press leaves the pointer and the focus where a person's would be.
        got.push(run(&app, &log, &name, kind, Door::Escape));
        got.push(run(&app, &log, &name, kind, Door::Enter));
        for i in 0..n {
            got.push(run(&app, &log, &name, kind, Door::Press(i)));
        }
    }
    // The copy with nothing to copy: Copy is off.
    facts(&app, 0);
    for door in [Door::Enter, Door::Escape, Door::Press(1)] {
        got.push(run(&app, &log, "k1 nothing to copy", ConfirmKind::CopyPicks, door));
    }
    app.set_confirm_kind(0);
    let want: Vec<&str> = BASE_ANSWERS.to_vec();
    let differing: Vec<String> = (0..got.len().max(want.len()))
        .filter(|&i| got.get(i).map(String::as_str) != want.get(i).copied())
        .map(|i| format!("row {i}:\n  now:  {}\n  BASE: {}", got.get(i).map_or("(none)", String::as_str), want.get(i).copied().unwrap_or("(none)")))
        .collect();
    assert!(differing.is_empty(), "{} answer(s) differ from BASE:\n{}\n\nall now:\n{}", differing.len(), differing.join("\n"), got.join("\n"));
}

/// THE DISPATCHER REFUSES A BUTTON THAT TAKES NO PRESS, whichever way the answer comes (the button itself refuses a
/// click first; this is the dispatcher's own check): the copy with nothing to copy, its Copy (place 1) answered
/// through the window's `confirm-answer` as a press would send it and through Enter's number, calls nothing and stays
/// open; a number that names no button and no key does nothing; Escape's number closes it; and a closed dialog
/// answers nothing.
///
/// FALSIFIER: drop the `enabled` check in `State::answer_to` (copy-picks is called, twice).
#[test]
fn the_dispatcher_refuses_a_button_that_takes_no_press() {
    let (app, log) = rig();
    facts(&app, 0);
    open(&app, ConfirmKind::CopyPicks);
    log.borrow_mut().clear();
    let via = app.global::<ui::ConfirmVia>();
    app.invoke_confirm_answer(1);
    app.invoke_confirm_answer(via.get_enter());
    app.invoke_confirm_answer(7); // no such button
    app.invoke_confirm_answer(-9); // no such key
    assert_eq!(*log.borrow(), Vec::<String>::new(), "nothing was called");
    assert_eq!(app.get_confirm_kind(), 1, "the dialog stays open");
    app.invoke_confirm_answer(via.get_escape());
    assert_eq!(app.get_confirm_kind(), 0, "Escape closes it");
    facts(&app, 3);
    app.invoke_confirm_answer(1);
    assert_eq!(*log.borrow(), Vec::<String>::new(), "a closed dialog answers nothing");
}

/// Recorded at BASE (`c05c8953`) by [`every_answer_calls_what_it_called_at_base`].
const BASE_ANSWERS: &[&str] = &[
    "k1 Escape: [] then kind 0, sheet false",
    "k1 Enter: [copy-picks (kind 1, sheet false);   content 2] then kind 1, sheet false",
    "k1 Press(0): [] then kind 0, sheet false",
    "k1 Press(1): [copy-picks (kind 1, sheet false);   content 2] then kind 1, sheet false",
    "k2 Escape: [] then kind 0, sheet false",
    "k2 Enter: [] then kind 0, sheet false",
    "k2 Press(0): [] then kind 0, sheet false",
    "k2 Press(1): [move-rejects (kind 2, sheet false)] then kind 2, sheet false",
    "k3 Escape: [] then kind 0, sheet false",
    "k3 Enter: [] then kind 0, sheet false",
    "k3 Press(0): [] then kind 0, sheet false",
    "k3 Press(1): [empty-rejected (kind 3, sheet false)] then kind 3, sheet false",
    "k4 Escape: [] then kind 0, sheet false",
    "k4 Enter: [] then kind 0, sheet false",
    "k4 Press(0): [] then kind 0, sheet false",
    "k4 Press(1): [discard-rotations (kind 4, sheet false)] then kind 4, sheet false",
    "k5 Escape: [] then kind 0, sheet false",
    "k5 Enter: [] then kind 0, sheet false",
    "k5 Press(0): [] then kind 0, sheet false",
    "k5 Press(1): [apply-rotations (kind 5, sheet false)] then kind 5, sheet false",
    "k6 Escape: [] then kind 0, sheet false",
    "k6 Enter: [] then kind 0, sheet false",
    "k6 Press(0): [] then kind 0, sheet false",
    "k6 Press(1): [delete-flag-reject (kind 6, sheet false)] then kind 6, sheet false",
    "k6 Press(2): [delete-recycle (kind 6, sheet false)] then kind 6, sheet false",
    "k7 Escape: [] then kind 0, sheet false",
    "k7 Enter: [] then kind 0, sheet false",
    "k7 Press(0): [] then kind 0, sheet false",
    "k7 Press(1): [xmp-backfill-confirm (kind 7, sheet false)] then kind 7, sheet false",
    "k8 Escape: [export-collide-cancel (kind 8, sheet false)] then kind 0, sheet true",
    "k8 Enter: [export-collide-cancel (kind 8, sheet false)] then kind 0, sheet true",
    "k8 Press(0): [export-collide-cancel (kind 8, sheet false)] then kind 0, sheet true",
    "k8 Press(1): [export-collide-skip (kind 0, sheet false)] then kind 9, sheet false",
    "k8 Press(2): [export-collide-overwrite (kind 0, sheet false)] then kind 9, sheet false",
    "k9 Escape: [export-cloud-cancel (kind 9, sheet false)] then kind 0, sheet true",
    "k9 Enter: [export-cloud-cancel (kind 9, sheet false)] then kind 0, sheet true",
    "k9 Press(0): [export-cloud-cancel (kind 9, sheet false)] then kind 0, sheet true",
    "k9 Press(1): [export-cloud-go (kind 0, sheet false)] then kind 0, sheet false",
    // Kind 10 (7 December 2026, after BASE): the reveal's question; its dialog closes before it answers the reveal.
    "k10 Escape: [reveal-folders-answer false (kind 0, sheet false)] then kind 0, sheet false",
    "k10 Enter: [reveal-folders-answer true (kind 0, sheet false)] then kind 0, sheet false",
    "k10 Press(0): [reveal-folders-answer false (kind 0, sheet false)] then kind 0, sheet false",
    "k10 Press(1): [reveal-folders-answer true (kind 0, sheet false)] then kind 0, sheet false",
    "k11 Escape: [stay (kind 0, sheet false)] then kind 0, sheet false",
    "k11 Enter: [stay (kind 0, sheet false)] then kind 0, sheet false",
    "k11 Press(0): [stay (kind 0, sheet false)] then kind 0, sheet false",
    "k11 Press(1): [leave (kind 0, sheet false)] then kind 0, sheet false",
    // Escape, Enter and Cancel drop the checked plan. Only the explicit button enables Auto-orient.
    "k12 Escape: [cancel-review (kind 0, sheet false)] then kind 0, sheet false",
    "k12 Enter: [cancel-review (kind 0, sheet false)] then kind 0, sheet false",
    "k12 Press(0): [cancel-review (kind 0, sheet false)] then kind 0, sheet false",
    "k12 Press(1): [turn-on-and-review (kind 0, sheet false)] then kind 0, sheet false",
    "k1 nothing to copy Enter: [] then kind 1, sheet false",
    "k1 nothing to copy Escape: [] then kind 0, sheet false",
    "k1 nothing to copy Press(1): [] then kind 1, sheet false",
];

// ── The notices' place ───────────────────────────────────────────────────────────────────────────────────────────

/// (x, y, width, height) rounded to a hundredth of a px, as text.
fn at(r: crate::test_rig::R) -> String {
    format!("({:.2}, {:.2}, {:.2}, {:.2})", r.0, r.1, r.2, r.3)
}

/// Where the card, its body, each of `lines` (the warning lines the row expects, in their order) and each button stand,
/// for kind `kind` opened after `set` wrote its facts (on the window and the rig's confirm dialog).
fn places(app: &MainWindow, name: &str, kind: ConfirmKind, lines: &[&str], set: &dyn Fn(&MainWindow, &State)) -> String {
    facts(app, 3);
    app.set_out_reject_count(0);
    set(app, &confirm_state());
    open(app, kind);
    let card = find(app, "MainWindow::cfhost / ModalHost::card");
    let mut out = format!("{name}: card {}", at(rect(card.first().expect("the card"))));
    out += &format!(", body {}", at(crate::test_rig::by_id(app, "MainWindow::confirmbody")));
    for line in lines {
        let found: Vec<E> = E::find_by_accessible_label(app, line).filter(|e| e.size().width > 1.0).collect();
        assert_eq!(found.len(), 1, "{name}: \"{line}\" is shown once");
        out += &format!(", \"{}\" {}", line.chars().take(12).collect::<String>(), at(rect(&found[0])));
    }
    for (i, b) in buttons(app).iter().enumerate() {
        out += &format!(", button {i} {}", at(rect(b)));
    }
    out
}

/// Check every notice in order, along with the card, body and button rectangles measured with Inter.
///
/// FALSIFIER: give the notices' element another font size or a spacing of its own in the markup (every row with a
/// line moves), or swap kind 1's two notices in the spec (the row with both reads them in the other order).
#[test]
fn the_notices_stand_where_they_stood_at_base() {
    let (app, _log) = rig();
    let rot = crate::review_selection::unapplied_rotation_notice(2);
    let cloud = crate::review_selection::cloud_download_notice(3);
    let (r, c) = (rot.as_str(), cloud.as_str());
    let got = [
        places(&app, "k1 none", ConfirmKind::CopyPicks, &[], &|_, _| {}),
        places(&app, "k1 rotation", ConfirmKind::CopyPicks, &[r], &|_, s| s.tell_copy_notices(r, "")),
        places(&app, "k1 cloud", ConfirmKind::CopyPicks, &[c], &|_, s| s.tell_copy_notices("", c)),
        places(&app, "k1 both", ConfirmKind::CopyPicks, &[r, c], &|_, s| s.tell_copy_notices(r, c)),
        places(&app, "k1 both with rejects", ConfirmKind::CopyPicks, &[r, c], &|a, s| {
            a.set_out_reject_count(2);
            a.set_out_include_label("Include 2 rejected photos".into());
            s.tell_copy_notices(r, c);
        }),
        places(&app, "k2 none", ConfirmKind::MoveRejects, &[], &|_, _| {}),
        places(&app, "k2 cloud", ConfirmKind::MoveRejects, &[c], &|_, s| s.tell_move(c)),
        places(&app, "k5 cloud", ConfirmKind::ApplyRotations, &[c], &|_, s| s.tell_apply(c)),
    ];
    app.set_confirm_kind(0);
    let want: Vec<&str> = BASE_PLACES.to_vec();
    let differing: Vec<String> = (0..got.len().max(want.len()))
        .filter(|&i| got.get(i).map(String::as_str) != want.get(i).copied())
        .map(|i| format!("now:  {}\nBASE: {}", got.get(i).map_or("(none)", String::as_str), want.get(i).copied().unwrap_or("(none)")))
        .collect();
    assert_eq!(got.len(), want.len(), "a place for every notice");
    assert!(differing.is_empty(), "{} row(s) differ from BASE:\n{}\n\nall now:\n{}", differing.len(), differing.join("\n"), got.join("\n"));
}

/// Geometry recorded by `the_notices_stand_where_they_stood_at_base` with Inter.
const BASE_PLACES: &[&str] = &[
    "k1 none: card (404.00, 335.00, 392.00, 175.00), body (420.00, 388.00, 360.00, 14.00), button 0 (420.00, 460.00, 176.00, 34.00), button 1 (604.00, 460.00, 176.00, 34.00)",
    "k1 rotation: card (404.00, 315.00, 392.00, 214.00), body (420.00, 368.00, 360.00, 14.00), \"2 photos hav\" (420.00, 440.00, 360.00, 27.00), button 0 (420.00, 479.00, 176.00, 34.00), button 1 (604.00, 479.00, 176.00, 34.00)",
    "k1 cloud: card (404.00, 322.00, 392.00, 201.00), body (420.00, 375.00, 360.00, 14.00), \"3 cloud-only\" (420.00, 447.00, 360.00, 14.00), button 0 (420.00, 473.00, 176.00, 34.00), button 1 (604.00, 473.00, 176.00, 34.00)",
    "k1 both: card (404.00, 302.00, 392.00, 240.00), body (420.00, 355.00, 360.00, 14.00), \"2 photos hav\" (420.00, 427.00, 360.00, 27.00), \"3 cloud-only\" (420.00, 466.00, 360.00, 14.00), button 0 (420.00, 492.00, 176.00, 34.00), button 1 (604.00, 492.00, 176.00, 34.00)",
    "k1 both with rejects: card (404.00, 274.00, 392.00, 296.00), body (420.00, 327.00, 360.00, 14.00), \"2 photos hav\" (420.00, 455.00, 360.00, 27.00), \"3 cloud-only\" (420.00, 494.00, 360.00, 14.00), button 0 (420.00, 520.00, 176.00, 34.00), button 1 (604.00, 520.00, 176.00, 34.00)",
    "k2 none: card (404.00, 351.00, 392.00, 142.00), body (420.00, 404.00, 360.00, 27.00), button 0 (420.00, 443.00, 176.00, 34.00), button 1 (604.00, 443.00, 176.00, 34.00)",
    "k2 cloud: card (404.00, 338.00, 392.00, 168.00), body (420.00, 391.00, 360.00, 27.00), \"3 cloud-only\" (420.00, 430.00, 360.00, 14.00), button 0 (420.00, 456.00, 176.00, 34.00), button 1 (604.00, 456.00, 176.00, 34.00)",
    "k5 cloud: card (404.00, 338.00, 392.00, 168.00), body (420.00, 391.00, 360.00, 27.00), \"3 cloud-only\" (420.00, 430.00, 360.00, 14.00), button 0 (420.00, 456.00, 176.00, 34.00), button 1 (604.00, 456.00, 176.00, 34.00)",
];

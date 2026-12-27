//! The confirm dialog (`confirm_dialog.rs`) as a person reads it, and its door and live step.
//!
//! The dialog draws the spec the door publishes. These rows pin what it draws against what each kind must say,
//! written out in the rows themselves ([`reads`]): each kind's own words in English as they stand in the dialog, and
//! in zh-CN and the pseudo-language `xx-TEST` the language pack's entry for that English; the words Rust composes in
//! other features as the facts hold them; each button's tone, whether it is the primary and whether it takes a press;
//! the count's colour; the card's width class and whether the copy's controls are mounted. Every kind, every variant
//! that changes a word, counts 1 and 2 for every plural, in the three languages; and again after the facts change with
//! the dialog open (the live step).

use std::cell::RefCell;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::OnceLock;

use falcon_ui as ui;
use slint::{ComponentHandle, Model, SharedString};

use i_slint_core::item_tree::ItemRc;
use i_slint_core::model::{ModelChangeListener, ModelChangeListenerContainer, ModelTracker};
use i_slint_core::properties::PropertyTracker;
use slint::Color;

use super::*;
use crate::test_rig::{boot, flush, hover};
use crate::{platform, support, Shot, SrcKind};

// ── The rig: a window, its own state wired as the app wires it, a language ───────────────────────────────────────

/// The window (`boot`) with this feature's state wired to it (replacing the rig's own, so the rows can read it).
fn rig() -> (MainWindow, Rc<State>) {
    let app = boot(1200.0, 800.0);
    let state = State::new();
    wire_markup(&app, state.clone());
    (app, state)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Lang {
    En,
    Zh,
    #[cfg(falcon_pseudo_language)]
    Pseudo,
}

fn langs() -> Vec<Lang> {
    #[allow(unused_mut)]
    let mut l = vec![Lang::En, Lang::Zh];
    #[cfg(falcon_pseudo_language)]
    l.push(Lang::Pseudo);
    l
}

/// Both sides speak `lang`: Slint's bundled translation and Rust's pack (the tests' per-thread choice).
fn speak(lang: Lang) {
    match lang {
        Lang::En => {
            crate::i18n::use_english();
            let _ = slint::select_bundled_translation("en");
        }
        Lang::Zh => {
            crate::i18n::use_test_pack("zh-CN", "none", include_str!("../translations/zh-CN.json"));
            slint::select_bundled_translation("zh-CN").expect("zh-CN is bundled");
        }
        #[cfg(falcon_pseudo_language)]
        Lang::Pseudo => {
            crate::i18n::use_pseudo_language();
            slint::select_bundled_translation("xx-TEST").expect("every non-release build bundles xx-TEST");
        }
    }
}

/// A language pack as the build embeds it, parsed once: zh-CN's, or the pseudo-language's. English has none.
fn pack(lang: Lang) -> Option<&'static serde_json::Map<String, serde_json::Value>> {
    fn parse(json: &str) -> serde_json::Map<String, serde_json::Value> {
        serde_json::from_str(json).expect("the pack parses")
    }
    static ZH: OnceLock<serde_json::Map<String, serde_json::Value>> = OnceLock::new();
    match lang {
        Lang::En => None,
        Lang::Zh => Some(ZH.get_or_init(|| parse(include_str!("../translations/zh-CN.json")))),
        #[cfg(falcon_pseudo_language)]
        Lang::Pseudo => {
            static XX: OnceLock<serde_json::Map<String, serde_json::Value>> = OnceLock::new();
            Some(XX.get_or_init(|| parse(include_str!("../translations/test/xx-TEST.json"))))
        }
    }
}

/// One of the dialog's own words as a person reads it in `lang`: the English, or the pack's entry for it (every word
/// of the dialog is in both packs).
fn say(lang: Lang, english: &str) -> SharedString {
    match pack(lang) {
        None => english.into(),
        Some(p) => p.get(english).and_then(|v| v.as_str()).unwrap_or_else(|| panic!("[{lang:?}] the pack holds \"{english}\"")).into(),
    }
}

/// A counted phrase's form for `n` as a person reads it in `lang`: English's singular for one and its plural for any
/// other count; zh-CN's one form, for every count; the pseudo-language's `one` and `other` as English counts.
fn say_n(lang: Lang, one: &str, other: &str, n: i32) -> SharedString {
    let Some(p) = pack(lang) else { return if n == 1 { one.into() } else { other.into() } };
    let forms = p.get(one).unwrap_or_else(|| panic!("[{lang:?}] the pack holds \"{one}\""));
    let form = if lang == Lang::Zh || n != 1 { "other" } else { "one" };
    forms.get(form).and_then(|v| v.as_str()).unwrap_or_else(|| panic!("[{lang:?}] \"{one}\" has its form {form}")).into()
}

/// WHAT EACH KIND MUST SAY, written out: its own words as they stand in the dialog (through [`say`] and [`say_n`]), the
/// words Rust composes elsewhere as the facts hold them, its warning lines in their order, each button's words, tone,
/// whether it is the primary and whether it takes a press, the count and its colour, the card's width and whether the
/// copy's controls are mounted. Independent of [`spec`], which the table checks against it (the buttons' answers and
/// Enter are not drawn: `confirm_answers_tests.rs` holds them).
fn reads(kind: ConfirmKind, f: &Facts, lang: Lang) -> ConfirmSpec {
    use ui::ConfirmCountTone as Ink;
    use ui::DialogTone as Tone;
    use ConfirmKind as K;
    let s = |english: &str| say(lang, english);
    let n = |one: &str, other: &str, count: i32| say_n(lang, one, other, count);
    let button = |text: SharedString, tone, primary, enabled| SpecButton { text, tone, primary, enabled, answer: ConfirmAnswer::Cancel };
    let cancel = || button(s("Cancel"), Tone::Quiet, false, true);
    let lines = |l: &[&SharedString]| l.iter().filter(|x| !x.is_empty()).map(|x| (*x).clone()).collect::<Vec<_>>();
    let card = |count: Option<(i32, Ink)>, title, body, notices, buttons, wide| ConfirmSpec {
        show_count: count.is_some(),
        count: count.map_or(0, |c| c.0),
        count_tone: count.map_or(Ink::Accent, |c| c.1),
        title,
        body,
        notices,
        buttons,
        wide,
        extra: ui::ConfirmExtra::None,
        enter: ConfirmAnswer::Cancel,
        ..ConfirmSpec::default()
    };
    // The rotation pair's count: the open folder's, or the Library's its question told; and the folders it names (two
    // or more hold the Library's turns).
    let rotated = match f.told.rotations {
        RotationsAsked::Folder => f.count_rotated,
        RotationsAsked::Library { photos, .. } => photos,
    };
    let folders = match f.told.rotations {
        RotationsAsked::Library { folders, .. } if folders >= 2 => Some(folders),
        _ => None,
    };
    // Kind 7's count: the open folder's rated photos, or those of the several folders its asker told.
    let rated = match f.told.sidecars {
        SidecarsAsked::Folder => f.count_rated,
        SidecarsAsked::Folders { photos, .. } => photos,
    };
    let in_folders = |one: &str, other: &str, k: i32| -> SharedString { n(one, other, k).as_str().replace("{n}", &k.to_string()).into() };
    match kind {
        K::CopyPicks => ConfirmSpec {
            extra: ui::ConfirmExtra::CopyOptions,
            ..card(
                Some((f.count_out_col1, Ink::Accent)),
                f.told.out_confirm_title.clone(),
                f.told.out_confirm_body.clone(),
                lines(&[&f.told.copy_rot_notice, &f.told.copy_cloud_notice]),
                vec![cancel(), button(s("Copy picks"), Tone::Plain, true, f.count_out_col1 > 0)],
                false,
            )
        },
        K::MoveRejects => card(
            Some((f.count_rejects, Ink::Danger)),
            n("rejects → move to ./Rejected", "rejects → move to ./Rejected", f.count_rejects),
            s("Moves the RAW + image out of the folder — reversible (they go to ./Rejected, not the bin)."),
            lines(&[&f.told.move_cloud_notice]),
            vec![cancel(), button(s("Move rejects"), Tone::Destructive, true, true)],
            false,
        ),
        K::EmptyRejected => card(
            Some((f.count_bin, Ink::Danger)),
            f.told.empty_confirm_title.clone(),
            f.told.empty_confirm_body.clone(),
            Vec::new(),
            vec![cancel(), button(f.told.empty_confirm_label.clone(), Tone::Destructive, true, true)],
            false,
        ),
        K::DiscardRotations => card(
            Some((rotated, Ink::Text)),
            match folders {
                Some(k) => in_folders("manual rotations in {n} folder → discard", "manual rotations in {n} folders → discard", k),
                None => n("manual rotation → discard", "manual rotations → discard", rotated),
            },
            match f.told.rotations {
                RotationsAsked::Folder => s("Removes the manual rotations recorded for this folder — image files are untouched."),
                RotationsAsked::Library { folders, .. } if folders >= 2 => s("Removes the manual rotations recorded in these folders — image files are untouched."),
                RotationsAsked::Library { .. } => s("Removes the manual rotations recorded for these photos — image files are untouched."),
            },
            Vec::new(),
            vec![cancel(), button(s("Discard rotations"), Tone::Warn, true, true)],
            false,
        ),
        K::ApplyRotations => card(
            Some((rotated, Ink::Text)),
            match folders {
                Some(k) => in_folders("rotations in {n} folder → write to photos", "rotations in {n} folders → write to photos", k),
                None => n("rotation → write to photos", "rotations → write to photos", rotated),
            },
            s("Writes the rotation into each photo's EXIF (JPGs) or an XMP sidecar (RAW) — pixels untouched, timestamps update."),
            lines(&[&f.told.apply_cloud_notice]),
            vec![cancel(), button(s("Apply rotations"), Tone::Warn, true, true)],
            false,
        ),
        K::Delete => card(
            None,
            f.told.delete_title.clone(),
            f.told.delete_body.clone(),
            Vec::new(),
            vec![cancel(), button(s("Mark as rejected"), Tone::Plain, false, true), button(f.told.delete_confirm_label.clone(), Tone::Destructive, true, true)],
            true,
        ),
        K::WriteSidecars => card(
            Some((rated, Ink::Accent)),
            match f.told.sidecars {
                SidecarsAsked::Folders { folders: k, .. } if k >= 2 => in_folders("rated photos in {n} folder → write XMP sidecars", "rated photos in {n} folders → write XMP sidecars", k),
                _ => n("rated photo → write XMP sidecar", "rated photos → write XMP sidecars", rated),
            },
            {
                // Over several folders, the sentence its asker told for the folders that could not be read ends the
                // body, after a space.
                let body = s("Writes an .xmp sidecar beside each rated photo so Lightroom, Bridge and others can read the star rating. Existing sidecars are updated in place; unrated photos are skipped; the image files are never changed. Turning sync off later leaves these sidecars untouched.");
                match f.told.sidecars {
                    SidecarsAsked::Folders { .. } if !f.told.sidecars_unread.is_empty() => SharedString::from(format!("{body} {}", f.told.sidecars_unread)),
                    _ => body,
                }
            },
            Vec::new(),
            vec![cancel(), button(s("Write sidecars"), Tone::Plain, true, true)],
            false,
        ),
        K::ExportCollide => card(
            Some((f.told.web_collide_count, Ink::Warn)),
            f.told.web_collide_title.clone(),
            f.told.overwrite_confirm_body.clone(),
            Vec::new(),
            vec![cancel(), button(s("Skip existing"), Tone::Plain, false, true), button(s("Overwrite"), Tone::Warn, true, true)],
            true,
        ),
        K::ExportCloud => card(
            Some((f.told.web_cloud_count, Ink::Warn)),
            n("cloud-only photo → download, then export", "cloud-only photos → download, then export", f.told.web_cloud_count),
            s("These photos are stored only in the cloud. Exporting them downloads them to this computer first."),
            Vec::new(),
            vec![cancel(), button(s("Download and export"), Tone::Warn, true, true)],
            false,
        ),
        // The reveal's question: its two lines as the reveal composed them (`clipboard::reveal_words`).
        K::RevealFolders => card(
            Some((f.told.reveal_question.photos, Ink::Accent)),
            f.told.reveal_question.title.clone(),
            f.told.reveal_question.body.clone(),
            Vec::new(),
            vec![cancel(), button(s("Reveal"), Tone::Plain, true, true)],
            false,
        ),
        K::LeaveFolder => card(
            None,
            s("Leave without saving?"),
            s("Falcon couldn’t read this folder’s review data. If you leave, your changes to ratings, flags, rejects and rotations will be lost."),
            Vec::new(),
            vec![button(s("Stay"), Tone::Quiet, false, true), button(s("Leave without saving"), Tone::Destructive, true, true)],
            false,
        ),
        K::ReviewRotations => card(
            Some((f.told.rotation_review.photos, Ink::Warn)),
            n("pending rotation", "pending rotations", f.told.rotation_review.photos),
            f.told.rotation_review.body.clone(),
            f.told.rotation_review.warnings.clone(),
            vec![cancel(), button(s("Turn on and review"), Tone::Warn, true, true)],
            false,
        ),
    }
}

/// Writes every fact where [`Facts::read`] reads it: the counts into the window's root properties, and what the
/// features tell the dialog through its commands, as they do.
fn write_facts(app: &MainWindow, state: &State, f: &Facts) {
    app.set_count_out_col1(f.count_out_col1);
    app.set_count_rejects(f.count_rejects);
    app.set_count_bin(f.count_bin);
    app.set_count_rated(f.count_rated);
    app.set_count_rotated(f.count_rotated);
    let t = &f.told;
    state.tell_copy(t.out_confirm_title.clone(), t.out_confirm_body.clone());
    state.tell_copy_notices(t.copy_rot_notice.clone(), t.copy_cloud_notice.clone());
    state.tell_move(t.move_cloud_notice.clone());
    state.tell_empty(t.empty_confirm_title.clone(), t.empty_confirm_body.clone(), t.empty_confirm_label.clone());
    state.tell_delete(t.delete_title.clone(), t.delete_body.clone(), t.delete_confirm_label.clone());
    if let FilesAsked::Library(said) = &t.files {
        state.tell_library_files(said.clone());
    }
    match t.rotations {
        RotationsAsked::Folder => state.tell_apply(t.apply_cloud_notice.clone()),
        RotationsAsked::Library { photos, folders } => state.tell_library_rotations(photos, folders, t.apply_cloud_notice.clone()),
    }
    state.tell_collide(t.web_collide_count, t.web_collide_title.clone());
    state.tell_cloud(t.web_cloud_count);
    state.tell_overwrite(t.overwrite_confirm_body.clone());
    state.tell_reveal(t.reveal_question.photos, t.reveal_question.title.clone(), t.reveal_question.body.clone());
    state.tell_rotation_review(t.rotation_review.clone());
    match t.sidecars {
        SidecarsAsked::Folder => state.tell_folder_sidecars(),
        SidecarsAsked::Folders { photos, folders } => state.tell_folders_sidecars(photos, folders, t.sidecars_unread.clone()),
    }
}

/// `f` with what the features told the dialog edited by `edit`.
fn with(mut f: Facts, edit: impl FnOnce(&mut Told)) -> Facts {
    edit(&mut f.told);
    f
}

// ── The rows: every kind and every variant that changes a word ───────────────────────────────────────────────────

/// One row: a kind, the facts it opens with, and the copy's controls' state (kind 1's "Include N rejected photos?"
/// row mounts while the set has rejects; the content choice).
struct Row {
    name: String,
    kind: ConfirmKind,
    facts: Facts,
    out_rejects: i32,
    content: i32,
}

fn one_photo() -> Shot {
    Shot {
        id: 0,
        name: "IMG_0001".into(),
        raw: None,
        jpg: Some(PathBuf::from("IMG_0001.png")),
        has_raw: false,
        has_jpg: true,
        kind: SrcKind::Png,
        cloud_placeholder: false,
        sniffed: None,
    }
}

/// The rows, their words composed by the app's own composers in the language spoken now.
fn rows() -> Vec<Row> {
    let mut rows = Vec::new();
    let mut add = |name: String, kind: ConfirmKind, facts: Facts, out_rejects: i32, content: i32| {
        rows.push(Row { name, kind, facts, out_rejects, content })
    };
    let s = |t: String| SharedString::from(t);
    // Kind 1: the copy. With and without rejects, each notice, both notices (their order), nothing to copy, each
    // content choice, counts 1 and 2.
    let copy = |n: usize, content: i32| {
        with(Facts { count_out_col1: n as i32, ..Facts::default() }, |t| {
            (t.out_confirm_title, t.out_confirm_body) = (s(support::out_confirm_title(0, n)), s(support::out_confirm_body(0, n, content)));
        })
    };
    for n in [1, 2] {
        add(format!("k1 count {n} with rejects"), ConfirmKind::CopyPicks, copy(n, 0), 3, 0);
        add(format!("k1 count {n} without rejects"), ConfirmKind::CopyPicks, copy(n, 0), 0, 0);
    }
    add("k1 rotation notice".into(), ConfirmKind::CopyPicks, with(copy(3, 0), |t| t.copy_rot_notice = s(crate::review_selection::unapplied_rotation_notice(2))), 0, 0);
    add("k1 cloud notice".into(), ConfirmKind::CopyPicks, with(copy(3, 0), |t| t.copy_cloud_notice = s(crate::review_selection::cloud_download_notice(4))), 2, 0);
    add(
        "k1 both notices".into(),
        ConfirmKind::CopyPicks,
        with(copy(3, 0), |t| (t.copy_rot_notice, t.copy_cloud_notice) = (s(crate::review_selection::unapplied_rotation_notice(1)), s(crate::review_selection::cloud_download_notice(2)))),
        3,
        0,
    );
    add("k1 nothing to copy".into(), ConfirmKind::CopyPicks, copy(0, 0), 2, 0);
    for content in [1, 2] {
        add(format!("k1 content {content}"), ConfirmKind::CopyPicks, copy(3, content), 0, content);
    }
    // Kind 2: the move, counts 1 and 2, with the cloud notice.
    for n in [1, 2] {
        add(format!("k2 count {n}"), ConfirmKind::MoveRejects, Facts { count_rejects: n, ..Facts::default() }, 0, 0);
    }
    add("k2 cloud notice".into(), ConfirmKind::MoveRejects, with(Facts { count_rejects: 5, ..Facts::default() }, |t| t.move_cloud_notice = s(crate::review_selection::cloud_download_notice(3))), 0, 0);
    // Kind 3: its two routes (the bin, and for good on a drive without one), counts 1 and 2.
    for for_good in [false, true] {
        for n in [1usize, 2] {
            let (title, body, label) = support::empty_words(for_good, n);
            let facts = with(Facts { count_bin: n as i32, ..Facts::default() }, |t| {
                (t.empty_confirm_title, t.empty_confirm_body, t.empty_confirm_label) = (s(title), s(body), s(label));
            });
            add(format!("k3 for good {for_good} count {n}"), ConfirmKind::EmptyRejected, facts, 0, 0);
        }
    }
    // Kinds 4, 5 and 7: counts 1 and 2; kind 5 with its cloud notice.
    for n in [1, 2] {
        add(format!("k4 count {n}"), ConfirmKind::DiscardRotations, Facts { count_rotated: n, ..Facts::default() }, 0, 0);
        add(format!("k5 count {n}"), ConfirmKind::ApplyRotations, Facts { count_rotated: n, ..Facts::default() }, 0, 0);
        add(format!("k7 count {n}"), ConfirmKind::WriteSidecars, Facts { count_rated: n, ..Facts::default() }, 0, 0);
    }
    add("k5 cloud notice".into(), ConfirmKind::ApplyRotations, with(Facts { count_rotated: 4, ..Facts::default() }, |t| t.apply_cloud_notice = s(crate::review_selection::cloud_download_notice(1))), 0, 0);
    // Kinds 4 and 5 asked by the Library (its count told, not the open folder's): one photo, photos of one folder, and
    // photos of two folders (the titles and Discard's body name them: the owner's pick, 24 November 2026); kind 5 with
    // its cloud line.
    for (photos, folders) in [(1, 1), (3, 1), (3, 2)] {
        let library = |t: &mut Told| t.rotations = RotationsAsked::Library { photos, folders };
        add(format!("k4 library {photos} in {folders}"), ConfirmKind::DiscardRotations, with(Facts { count_rotated: 9, ..Facts::default() }, library), 0, 0);
        add(format!("k5 library {photos} in {folders}"), ConfirmKind::ApplyRotations, with(Facts { count_rotated: 9, ..Facts::default() }, library), 0, 0);
    }
    // Kind 7 asked over several folders (`xmp_catch_up.rs`: its count told, not the open folder's): one photo, photos
    // of one folder, and photos of two folders (the title names them: the main session's decision, 7 December 2026).
    for (photos, folders) in [(1, 1), (3, 1), (3, 2)] {
        add(format!("k7 folders {photos} in {folders}"), ConfirmKind::WriteSidecars,
            with(Facts { count_rated: 9, ..Facts::default() }, |t| t.sidecars = SidecarsAsked::Folders { photos, folders }), 0, 0);
    }
    // Kind 7 over several folders with folders whose ratings could not be read (the owner, 13 December 2026, answer
    // 2(b) B): the sentence its asker told ends the body; one folder and three.
    for unread in [1, 3] {
        add(format!("k7 folders 3 in 2, {unread} unread"), ConfirmKind::WriteSidecars, with(Facts { count_rated: 9, ..Facts::default() }, |t| {
            (t.sidecars, t.sidecars_unread) = (SidecarsAsked::Folders { photos: 3, folders: 2 }, s(crate::xmp_catch_up::unreadable_words(unread).unwrap()));
        }), 0, 0);
    }
    add("k5 library cloud notice".into(), ConfirmKind::ApplyRotations, with(Facts { count_rotated: 9, ..Facts::default() }, |t| {
        (t.rotations, t.apply_cloud_notice) = (RotationsAsked::Library { photos: 5, folders: 3 }, s(crate::review_selection::cloud_download_notice(2)));
    }), 0, 0);
    // Kind 6: one photo and a selection.
    let single = crate::one_delete_words(&support::DeleteRoute::NoBin, &one_photo(), 1);
    add(
        "k6 single".into(),
        ConfirmKind::Delete,
        with(Facts::default(), |t| (t.delete_title, t.delete_body, t.delete_confirm_label) = (s(single.title), s(single.body), s(single.confirm))),
        0,
        0,
    );
    let plural = support::bulk_delete_words(&support::DeleteRoute::Bin { asks: true }, 3, 4, 1);
    add(
        "k6 plural".into(),
        ConfirmKind::Delete,
        with(Facts::default(), |t| (t.delete_title, t.delete_body, t.delete_confirm_label) = (s(plural.title), s(plural.body), s(plural.confirm))),
        0,
        0,
    );
    // Kinds 8 and 9: the export's two questions, counts 1 and 2.
    for n in [1usize, 2] {
        let facts = with(Facts::default(), |t| {
            t.web_collide_count = n as i32;
            t.web_collide_title = s(support::web_collide_title(n, 5));
            t.overwrite_confirm_body = s(platform::overwrite_confirm_body());
        });
        add(format!("k8 count {n}"), ConfirmKind::ExportCollide, facts, 0, 0);
        add(format!("k9 count {n}"), ConfirmKind::ExportCloud, with(Facts::default(), |t| t.web_cloud_count = n as i32), 0, 0);
    }
    // Kind 10: the reveal's question, with each platform's file manager.
    for (photos, folders, manager) in [(3, 2, "Finder"), (12, 5, "Explorer")] {
        let (title, body) = crate::clipboard::reveal_words(folders, manager);
        let reveal = |t: &mut Told| t.reveal_question = crate::confirm_dialog::RevealAsked { photos, title: title.into(), body: body.into() };
        add(format!("k10 {photos} in {folders}, {manager}"), ConfirmKind::RevealFolders, with(Facts::default(), reveal), 0, 0);
    }
    add("k11 unsaved marks".into(), ConfirmKind::LeaveFolder, Facts::default(), 0, 0);
    for photos in [1, 5] {
        let review = |t: &mut Told| t.rotation_review = crate::confirm_dialog::RotationReview {
            photos,
            body: "Auto-orient is off.".into(),
            warnings: vec!["Check these photos.".into()],
        };
        add(format!("k12 {photos}"), ConfirmKind::ReviewRotations, with(Facts::default(), review), 0, 0);
    }
    for r in &mut rows {
        r.facts.can_copy = r.facts.count_out_col1 > 0;
    }
    rows
}

/// The facts changed while the dialog is open: every count moves (a plural's form with it) and every word Rust
/// composed elsewhere is rewritten, as the tick's composers do.
fn changed(f: &Facts) -> Facts {
    let more = |t: &SharedString| if t.is_empty() { t.clone() } else { SharedString::from(format!("{t} +")) };
    let f = Facts {
        told: Told {
            web_collide_count: f.told.web_collide_count + 10,
            web_cloud_count: f.told.web_cloud_count + 10,
            export_asker: match f.told.export_asker { ExportAsked::Folder => ExportAsked::Library, ExportAsked::Library => ExportAsked::Folder },
            out_confirm_title: more(&f.told.out_confirm_title),
            out_confirm_body: more(&f.told.out_confirm_body),
            empty_confirm_title: more(&f.told.empty_confirm_title),
            empty_confirm_body: more(&f.told.empty_confirm_body),
            empty_confirm_label: more(&f.told.empty_confirm_label),
            delete_title: more(&f.told.delete_title),
            delete_body: more(&f.told.delete_body),
            delete_confirm_label: more(&f.told.delete_confirm_label),
            web_collide_title: more(&f.told.web_collide_title),
            overwrite_confirm_body: more(&f.told.overwrite_confirm_body),
            copy_rot_notice: more(&f.told.copy_rot_notice),
            copy_cloud_notice: more(&f.told.copy_cloud_notice),
            move_cloud_notice: more(&f.told.move_cloud_notice),
            apply_cloud_notice: more(&f.told.apply_cloud_notice),
            rotations: match f.told.rotations {
                RotationsAsked::Folder => RotationsAsked::Folder,
                RotationsAsked::Library { photos, folders } => RotationsAsked::Library { photos: photos + 10, folders: folders + 10 },
            },
            files: f.told.files.clone(),
            rotation_review: crate::confirm_dialog::RotationReview {
                photos: f.told.rotation_review.photos + 10,
                body: more(&f.told.rotation_review.body),
                warnings: f.told.rotation_review.warnings.iter().map(more).collect(),
            },
            reveal_question: crate::confirm_dialog::RevealAsked {
                photos: f.told.reveal_question.photos + 10,
                title: more(&f.told.reveal_question.title),
                body: more(&f.told.reveal_question.body),
            },
            sidecars: match f.told.sidecars {
                SidecarsAsked::Folder => SidecarsAsked::Folder,
                SidecarsAsked::Folders { photos, folders } =>
                    SidecarsAsked::Folders { photos: photos + 10, folders: folders + 10 },
            },
            sidecars_unread: more(&f.told.sidecars_unread),
        },
        count_out_col1: f.count_out_col1 + 10,
        count_rejects: f.count_rejects + 10,
        count_bin: f.count_bin + 10,
        count_rated: f.count_rated + 10,
        count_rotated: f.count_rotated + 10,
        can_copy: false,
    };
    Facts { can_copy: f.count_out_col1 > 0, ..f }
}

// ── What the dialog draws, read from its elements ────────────────────────────────────────────────────────────────

/// A button as drawn: its label, and the rest fill and rim its look gives it (no pointer over it).
#[derive(Debug, PartialEq)]
struct DrawnButton {
    text: String,
    fill: Color,
    rim: Color,
}

/// What the confirm dialog draws now.
#[derive(Debug, PartialEq)]
struct Drawn {
    /// The count's text and colour, when it is mounted.
    count: Option<(String, Color)>,
    title: String,
    body: String,
    notices: Vec<String>,
    buttons: Vec<DrawnButton>,
    card_width: f32,
    /// The copy's controls (the content choice) are mounted.
    copy_options: bool,
}

fn types_and_ids(item: &ItemRc) -> Vec<(String, String)> {
    let n = item.element_count().unwrap_or(0);
    (0..n).flat_map(|k| item.element_type_names_and_ids(k).unwrap_or_default()).map(|(t, i)| (t.to_string(), i.to_string())).collect()
}

fn text_of(item: &ItemRc) -> Option<(String, Color, i32)> {
    use i_slint_core::items::{ComplexText, SimpleText};
    if let Some(t) = item.downcast::<SimpleText>() {
        let t = t.as_pin_ref();
        return Some((t.text().to_string(), t.color().color(), t.font_weight()));
    }
    item.downcast::<ComplexText>().map(|t| {
        let t = t.as_pin_ref();
        (t.text().to_string(), t.color().color(), t.font_weight())
    })
}

fn fill_and_rim(item: &ItemRc) -> Option<(Color, Color)> {
    use i_slint_core::items::{BasicBorderRectangle, BorderRectangle};
    if let Some(r) = item.downcast::<BorderRectangle>() {
        let r = r.as_pin_ref();
        return Some((r.background().color(), r.border_color().color()));
    }
    item.downcast::<BasicBorderRectangle>().map(|r| {
        let r = r.as_pin_ref();
        (r.background().color(), r.border_color().color())
    })
}

/// The first Text under `item`, depth first.
fn first_text(item: &ItemRc) -> Option<String> {
    if let Some((t, _, _)) = text_of(item) {
        return Some(t);
    }
    let mut c = item.first_child();
    while let Some(ch) = c {
        if let Some(t) = first_text(&ch) {
            return Some(t);
        }
        c = ch.next_sibling();
    }
    None
}

#[derive(Default)]
struct Walk {
    /// (text, colour, weight, element id) of every Text outside the buttons and the copy's controls, in paint order.
    texts: Vec<(String, Color, i32, String)>,
    buttons: Vec<DrawnButton>,
    copy_options: bool,
}

fn walk(item: &ItemRc, out: &mut Walk) {
    let kinds = types_and_ids(item);
    let is = |name: &str| kinds.iter().any(|(t, _)| t == name);
    if is("ActionBtn") {
        let (fill, rim) = fill_and_rim(item).expect("a button's own rectangle");
        out.buttons.push(DrawnButton { text: first_text(item).unwrap_or_default(), fill, rim });
        return;
    }
    if is("Seg") {
        out.copy_options = true;
        return;
    }
    if is("ToggleRow") {
        return;
    }
    if let Some((text, color, weight)) = text_of(item) {
        let id = kinds.iter().map(|(_, i)| i.clone()).find(|i| !i.is_empty()).unwrap_or_default();
        out.texts.push((text, color, weight, id));
    }
    let mut c = item.first_child();
    while let Some(ch) = c {
        walk(&ch, out);
        c = ch.next_sibling();
    }
}

/// Reads the dialog as drawn: the headline's count (weight 700) and title (weight 600), the body (`confirmbody`), the
/// notices (every other Text after the body, in order), the row's buttons, the card's width.
fn drawn(app: &MainWindow) -> Drawn {
    hover(app, 1.0, 790.0); // a layout pass, the pointer far from the card's buttons
    let boxes = crate::glass_wire_tests::items_with_id(app, "MainWindow::cfbox");
    assert_eq!(boxes.len(), 1, "the confirm dialog's body is mounted");
    let mut w = Walk::default();
    walk(&boxes[0], &mut w);
    let body_at = w.texts.iter().position(|t| t.3 == "MainWindow::confirmbody").expect("the body");
    let counts: Vec<_> = w.texts[..body_at].iter().filter(|t| t.2 == 700).collect();
    assert!(counts.len() <= 1, "one count at most: {counts:?}");
    let titles: Vec<_> = w.texts[..body_at].iter().filter(|t| t.2 != 700).collect();
    assert_eq!(titles.len(), 1, "one title: {titles:?}");
    let card = crate::test_rig::find(app, "MainWindow::cfhost / ModalHost::card");
    Drawn {
        count: counts.first().map(|t| (t.0.clone(), t.1)),
        title: titles[0].0.clone(),
        body: w.texts[body_at].0.clone(),
        notices: w.texts[body_at + 1..].iter().map(|t| t.0.clone()).collect(),
        buttons: w.buttons,
        card_width: card.first().expect("the card").size().width,
        copy_options: w.copy_options,
    }
}

/// What the dialog draws once its fades have landed: read once (a button reused from the last row starts its fill's
/// fade when it is first read), let 400 ms pass, read again.
fn settled(app: &MainWindow) -> Drawn {
    let _ = drawn(app);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(400));
    drawn(app)
}

/// What the dialog must draw for `s` (a kind's [`reads`]), in the terms [`drawn`] reads. A button's fill and rim are
/// `ActionBtn`'s rest look for its tone, primary and enabled on the dialog's glass (`controls.slint`: `base`,
/// `background`, `border-color`); the count's colour is the theme's colour for its tone; the card is 480 px wide for a
/// row of three, else 392 (Widen controls to fit text is off in the rig).
fn expected(app: &MainWindow, s: &ConfirmSpec) -> Drawn {
    let t = app.global::<ui::Theme>();
    let glass = app.global::<ui::BigGlass>().get_cf();
    let ink = match s.count_tone {
        ui::ConfirmCountTone::Accent => t.get_accent(),
        ui::ConfirmCountTone::Danger => t.get_danger(),
        ui::ConfirmCountTone::Text => t.get_text(),
        ui::ConfirmCountTone::Warn => t.get_warn(),
    };
    let well = if glass { t.get_dark_glass() } else { t.get_well() };
    let look = |b: &SpecButton| -> (Color, Color) {
        use ui::DialogTone as Tone;
        let base = match b.tone {
            Tone::Destructive => t.get_danger(),
            Tone::Quiet => if glass { t.get_dark_glass_hover() } else { t.get_well_hover() },
            Tone::Warn => t.get_warn(),
            Tone::Plain => t.get_accent(),
        };
        if !b.enabled {
            return (well, t.get_no_line());
        }
        let fill = if b.primary {
            base
        } else {
            match b.tone {
                Tone::Destructive => t.get_danger_soft(),
                Tone::Quiet => well,
                Tone::Warn => t.get_warn_soft(),
                Tone::Plain => t.get_accent_soft(),
            }
        };
        let rim = match b.tone {
            Tone::Destructive => t.get_danger(),
            Tone::Quiet => if glass { t.get_dark_glass_rim() } else { t.get_border_strong() },
            Tone::Warn => t.get_warn(),
            Tone::Plain => base,
        };
        (fill, rim)
    };
    Drawn {
        count: s.show_count.then(|| (s.count.to_string(), ink)),
        title: s.title.to_string(),
        body: s.body.to_string(),
        notices: s.notices.iter().map(|n| n.to_string()).collect(),
        buttons: s.buttons.iter().map(|b| { let (fill, rim) = look(b); DrawnButton { text: b.text.to_string(), fill, rim } }).collect(),
        card_width: if s.wide { 480.0 } else { 392.0 },
        copy_options: s.extra == ui::ConfirmExtra::CopyOptions,
    }
}

/// Every field that differs between what is drawn and what the kind must say, by name.
fn differences(d: &Drawn, e: &Drawn) -> Vec<String> {
    let mut out = Vec::new();
    let mut check = |field: &str, same: bool, got: String, want: String| {
        if !same {
            out.push(format!("{field}: drawn {got}, must read {want}"));
        }
    };
    check("count", d.count == e.count, format!("{:?}", d.count), format!("{:?}", e.count));
    check("title", d.title == e.title, format!("{:?}", d.title), format!("{:?}", e.title));
    check("body", d.body == e.body, format!("{:?}", d.body), format!("{:?}", e.body));
    check("notices", d.notices == e.notices, format!("{:?}", d.notices), format!("{:?}", e.notices));
    check("buttons", d.buttons == e.buttons, format!("{:?}", d.buttons), format!("{:?}", e.buttons));
    check("card width", (d.card_width - e.card_width).abs() < 0.5, format!("{}", d.card_width), format!("{}", e.card_width));
    check("copy options", d.copy_options == e.copy_options, format!("{}", d.copy_options), format!("{}", e.copy_options));
    out
}

/// THE DIALOG READS AS EACH KIND MUST: for every kind and every variant that changes a word, in English, zh-CN and
/// `xx-TEST`, the dialog opened through the door draws, field for field, what [`reads`] writes out for the row's facts;
/// and again after the facts change with the dialog open and the live step runs. The window also holds the spec built
/// from the row's facts (the door published it whole). Every difference of every row is collected and reported
/// together.
///
/// FALSIFIERS (each named in the failure it causes): a wrong tone (kind 2's primary `Tone::Warn` in `spec`: "buttons");
/// a swapped notice order (kind 1's `[copy_cloud_notice, copy_rot_notice]`: "notices" in the rows with both); a plural
/// form (kind 7's title through `tr(one)`: "title" in zh-CN and `xx-TEST`); a stale count after the facts change with
/// the dialog open (the step's key without the facts: "after the change"); the Library's rotation pair counting the open
/// folder (`rotations_count`: the window's `count_rotated` for the Library too: "count" and "title" in its rows; the
/// brief LTURN, run red, `redA`).
#[test]
fn the_dialog_reads_as_each_kind_must() {
    let mut faults = Vec::new();
    let mut seen = 0;
    for lang in langs() {
        let (app, state) = rig();
        speak(lang);
        let rows = rows();
        assert_eq!(rows.len(), 47, "include unsaved marks and both rotation-review counts");
        for row in rows {
            app.set_confirm_kind(0);
            crate::test_rig::frame(&app); // the last row's card is taken down
            app.set_out_reject_count(row.out_rejects);
            app.set_copy_content(row.content);
            write_facts(&app, &state, &row.facts);
            flush();
            ask(&app, &state, row.kind);
            flush();
            assert_eq!(published_spec(&app, &state), spec(row.kind, &row.facts), "[{lang:?}] {}: the window holds the spec built from the row's facts", row.name);
            for f in differences(&settled(&app), &expected(&app, &reads(row.kind, &row.facts, lang))) {
                faults.push(format!("[{lang:?}] {}: {f}", row.name));
            }
            // The facts change with the dialog open; the live step brings the spec along.
            let next = changed(&row.facts);
            write_facts(&app, &state, &next);
            if !matches!(step(&app, &state), Stepped::Published(_)) {
                faults.push(format!("[{lang:?}] {} after the change: the step did not republish", row.name));
            }
            flush();
            for f in differences(&settled(&app), &expected(&app, &reads(row.kind, &next, lang))) {
                faults.push(format!("[{lang:?}] {} after the change: {f}", row.name));
            }
            seen += 1;
        }
        app.set_confirm_kind(0);
    }
    speak(Lang::En);
    assert_eq!(seen, langs().len() * 47, "premise: every row of every language ran");
    assert!(faults.is_empty(), "{} difference(s) between the drawn dialog and what it must read:\n{}", faults.len(), faults.join("\n"));
}

/// The spec the window holds now, read back from its three properties (the answers and Enter, which are not drawn,
/// from the spec the publisher remembers; without one, the rows' places: Cancel first, the primary last, the
/// alternate between).
fn published_spec(app: &MainWindow, state: &State) -> ConfirmSpec {
    let w = app.get_confirm_words();
    let buttons = app.get_confirm_buttons();
    let n = buttons.row_count();
    let last = state.published();
    ConfirmSpec {
        show_count: w.show_count,
        count: w.count,
        count_tone: w.count_tone,
        title: w.title,
        body: w.body,
        notices: app.get_confirm_notices().iter().collect(),
        buttons: buttons
            .iter()
            .enumerate()
            .map(|(i, b)| SpecButton {
                text: b.text,
                tone: b.tone,
                primary: b.primary,
                enabled: b.enabled,
                answer: last.buttons.get(i).map_or(if i == 0 { ConfirmAnswer::Cancel } else if i + 1 == n { ConfirmAnswer::Primary } else { ConfirmAnswer::Alternate }, |b| b.answer),
            })
            .collect(),
        wide: w.wide,
        extra: w.extra,
        enter: last.enter,
        heading: w.heading,
        list: app.get_confirm_list().iter().collect(),
        places: w.places,
        library: w.library,
    }
}

// ── The door and the step ────────────────────────────────────────────────────────────────────────────────────────

/// A model's changes as they happen, each with the `confirm-kind` the window holds at that moment.
struct Recorder {
    app: slint::Weak<MainWindow>,
    log: RefCell<Vec<(String, i32)>>,
}

impl Recorder {
    fn note(&self, what: String) {
        let kind = self.app.upgrade().map_or(-1, |a| a.get_confirm_kind());
        self.log.borrow_mut().push((what, kind));
    }
}

impl ModelChangeListener for Recorder {
    fn row_changed(self: Pin<&Self>, row: usize) {
        self.note(format!("row {row} changed"));
    }
    fn row_added(self: Pin<&Self>, index: usize, count: usize) {
        self.note(format!("{count} added at {index}"));
    }
    fn row_removed(self: Pin<&Self>, index: usize, count: usize) {
        self.note(format!("{count} removed at {index}"));
    }
    fn reset(self: Pin<&Self>) {
        self.note("reset".into());
    }
}

fn record(app: &MainWindow, tracker: &dyn ModelTracker) -> Pin<Box<ModelChangeListenerContainer<Recorder>>> {
    let rec = Box::pin(ModelChangeListenerContainer::new(Recorder { app: app.as_weak(), log: RefCell::new(Vec::new()) }));
    tracker.attach_peer(rec.as_ref().model_peer());
    rec
}

fn log_of(rec: &Pin<Box<ModelChangeListenerContainer<Recorder>>>) -> Vec<(String, i32)> {
    rec.as_ref().get().log.borrow().clone()
}

/// THE DOOR publishes the spec BEFORE it sets the kind: while its buttons and notices are written, the window still
/// holds the closed kind; once it returns, the kind is set and the window holds the whole spec. The markup's door
/// (`confirm-ask`) is the same door.
///
/// FALSIFIER: set the kind first in `ask` (the button list's change is seen with kind 2), or drop the markup handler's
/// call (the panel's open stays closed).
#[test]
fn the_door_publishes_before_it_sets_the_kind() {
    let (app, state) = rig();
    write_facts(&app, &state, &with(Facts { count_rejects: 4, ..Facts::default() }, |t| t.move_cloud_notice = "two cloud-only files".into()));
    let buttons = record(&app, state.buttons_model().model_tracker());
    let notices = record(&app, state.notices_model().model_tracker());
    ask(&app, &state, ConfirmKind::MoveRejects);
    assert_eq!(log_of(&buttons), vec![("reset".to_string(), 0)], "the buttons are written while the dialog is still closed");
    assert_eq!(log_of(&notices), vec![("reset".to_string(), 0)], "the notices too");
    assert_eq!(app.get_confirm_kind(), 2, "then the kind is set");
    assert_eq!(app.get_confirm_words().count, 4, "and the window holds the spec");
    // The markup's door: `confirm-ask(kind)` opens through `ask`.
    app.set_confirm_kind(0);
    app.set_count_rotated(2);
    app.invoke_confirm_ask(4);
    assert_eq!(app.get_confirm_kind(), 4, "the markup's door opens its kind");
    assert_eq!(app.get_confirm_words().count, 2, "with its spec");
    assert_eq!(*state.published(), spec(ConfirmKind::DiscardRotations, &Facts::read(&app, &state)));
}

/// A CLOSED dialog's step reads one property, `confirm-kind`, and nothing else: run inside a property tracker, no
/// change of a fact dirties it, a change of the kind does.
///
/// FALSIFIER: read the facts before the closed check in `step` (a fact's change dirties the tracker).
#[test]
fn a_closed_dialogs_step_reads_one_property() {
    let (app, state) = rig();
    let tracker = Box::pin(PropertyTracker::<false, ()>::default());
    let stepped = tracker.as_ref().evaluate(|| step(&app, &state));
    assert_eq!(stepped, Stepped::Closed);
    let facts = Facts {
        told: Told {
            web_collide_count: 6,
            web_cloud_count: 7,
            export_asker: ExportAsked::Library,
            out_confirm_title: "a".into(),
            out_confirm_body: "b".into(),
            empty_confirm_title: "c".into(),
            empty_confirm_body: "d".into(),
            empty_confirm_label: "e".into(),
            delete_title: "f".into(),
            delete_body: "g".into(),
            delete_confirm_label: "h".into(),
            web_collide_title: "i".into(),
            overwrite_confirm_body: "j".into(),
            copy_rot_notice: "k".into(),
            copy_cloud_notice: "l".into(),
            move_cloud_notice: "m".into(),
            apply_cloud_notice: "n".into(),
            rotations: RotationsAsked::Library { photos: 6, folders: 2 },
            files: FilesAsked::Library(LibraryFiles { count: 8, title: "o".into(), list: vec!["p".into()], ..LibraryFiles::default() }),
            reveal_question: crate::confirm_dialog::RevealAsked { photos: 9, title: "q".into(), body: "r".into() },
            rotation_review: crate::confirm_dialog::RotationReview { photos: 2, body: "t".into(), warnings: vec!["u".into()] },
            sidecars: SidecarsAsked::Folders { photos: 10, folders: 3 },
            sidecars_unread: "s".into(),
        },
        count_out_col1: 1,
        count_rejects: 2,
        count_bin: 3,
        count_rated: 4,
        count_rotated: 5,
        can_copy: true,
    };
    write_facts(&app, &state, &facts);
    assert!(!tracker.is_dirty(), "a closed step read none of the facts");
    app.set_confirm_kind(3);
    assert!(tracker.is_dirty(), "it read the kind");
    assert_eq!(*state.published(), ConfirmSpec::default(), "and published nothing");
}

/// A REPUBLISH WITH EQUAL FACTS writes nothing: the step builds nothing, and a publish of the same spec writes no
/// property and no row.
///
/// FALSIFIER: drop the step's key comparison (it republishes: `Published`), or write `confirm-words` and the rows
/// unconditionally in `publish` (the writes are not zero, the recorders see rows).
#[test]
fn a_republish_with_equal_facts_writes_nothing() {
    let (app, state) = rig();
    write_facts(&app, &state, &Facts { count_rated: 3, ..Facts::default() });
    ask(&app, &state, ConfirmKind::WriteSidecars);
    let buttons = record(&app, state.buttons_model().model_tracker());
    let notices = record(&app, state.notices_model().model_tracker());
    assert_eq!(step(&app, &state), Stepped::Same, "equal facts: the step builds nothing");
    let again = spec(ConfirmKind::WriteSidecars, &Facts::read(&app, &state));
    assert_eq!(publish(&state, &app, &again), Writes::default(), "the same spec writes nothing");
    assert!(log_of(&buttons).is_empty() && log_of(&notices).is_empty(), "no row is touched");
}

/// A CHANGED BUTTON ROW keeps its element: the publisher changes that row in place (`row_changed`, which a Slint
/// repeater applies to the element it has), never replacing the list (`reset`, which re-creates every element and
/// loses a pressed pointer), and touches no other row; a list whose length changes is replaced.
///
/// FALSIFIER: `set_vec` every list in `publish` (the recorder sees `reset`).
#[test]
fn a_changed_button_row_keeps_its_element() {
    let (app, state) = rig();
    write_facts(&app, &state, &Facts { count_out_col1: 0, ..Facts::default() });
    ask(&app, &state, ConfirmKind::CopyPicks);
    assert!(!app.get_confirm_buttons().row_data(1).expect("Copy").enabled, "nothing to copy: Copy takes no press");
    let buttons = record(&app, state.buttons_model().model_tracker());
    let notices = record(&app, state.notices_model().model_tracker());
    app.set_count_out_col1(3);
    assert!(matches!(step(&app, &state), Stepped::Published(Writes { rows: 1, lists: 0, .. })), "one row changed in place");
    assert_eq!(log_of(&buttons), vec![("row 1 changed".to_string(), 1)], "only Copy's row, in place");
    assert!(app.get_confirm_buttons().row_data(1).expect("Copy").enabled, "Copy takes a press");
    // A notice appears: the list's length changes, so the list is replaced.
    state.tell_copy_notices("one rotation not applied", "");
    assert!(matches!(step(&app, &state), Stepped::Published(Writes { lists: 1, .. })));
    assert_eq!(log_of(&notices), vec![("reset".to_string(), 1)]);
    assert_eq!(log_of(&buttons).len(), 1, "the buttons are untouched");
}


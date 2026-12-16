//! TURNING IN THE LIBRARY (the round plan's section 5, item 2; the brief LTURN, 24 November 2026): the Library's side
//! of a turn, as the photo view on one folder turns a photo (THE REFERENCE: `rotation_controls.rs`, its R and Shift+R,
//! its menus' Rotate rows, its animated-GIF refusal and its words). The action and its one history stamp are
//! `library_marks::turn`, called ONCE per action; nothing here writes review data and nothing here draws: the roll's
//! tiles and the Review panel's rows over it follow the manager's turn journal (`roll_model::managed_turns`).
//!
//! - **The keys** ([`turn_key`]: the key ladder's Library arm, `keyboard.rs`, and the Mac menu bar's Rotate with no
//!   menu open, `frame_control.rs`): R and Shift+R (the photo view's `rotcw` and `rotccw`, read through the same keymap)
//!   act as the mark keys act (`roll_marks.rs`): with a selection on the chosen photos (`group_target`, asked as
//!   `Asker::of_keys`), else on the outlined photo; on Months and Years nothing and no words (P14); an outlined tile not
//!   wholly in view is brought into view by the first press, which turns nothing (P15).
//! - **The menus' Rotate rows** ([`menu_turn`], from `roll_menu.rs`'s `RollRows::turn`): the menu's photo, or the
//!   selection on a counted row.
//! - **The photo view on a list of several folders** ([`photo_view_turn`], from `rotation_controls.rs`'s two handlers,
//!   after their own gates and GIF check): its positions bound by the marks' binder (`roll_marks::bind_positions`).
//! - **Which photo may turn**: the photo view's verdict, its ONE body (`main.rs`, `rotate_verdict`), remembered for a
//!   tile by its folder and name: one photo is probed (a one-photo action may read that file); a selection skips an
//!   unchecked GIF that is still only in the cloud, without opening it.
//! - **The words** (the photo view's): a turn of the photo the person is looking at says nothing; a turn from a menu
//!   on a tile that is not the outlined one says "Rotated — NAME"; a group says `bulk_rotate_sentence` with its GIF and
//!   cloud clauses; a GIF that cannot turn says the photo view's refusal, once a second for a held key, naming the photo
//!   when it is not the outlined one; folders that refuse (their review data unreadable) say
//!   `library_marks::refused_turn_words`. The roll speaks through its own voice (`roll_choice::say`), as its marks do.
//! - **The photo view's copy** ([`shown`]): the photo view draws every turn from its own turn state (`RotState`'s
//!   display turns, read by the stage, the strip, the grid and its Review panel). While its list spans several
//!   folders, the manager's journal holds that list's turns: each receipt's new value is written into the photo view's
//!   state for the photo's place in its list BEFORE its pictures are invalidated (risk R7: the invalidation writes the
//!   value it reads into the roll's index), by the photo view's side registered once ([`wire_photo`]). The same copy
//!   follows an Undo or a Redo (`roll_marks::mark_step`) and a Library Apply or Discard (`library_rotations.rs`), from
//!   the roll or from the photo view, so the photo view shows the journal's turns whenever it is shown again.
use super::*;
use crate::{
    identity::FolderIx,
    library_marks::{self, Marked},
    roll_model::{MarkPhoto, MarkSelection},
    support,
    RotDoor, RotVerdict,
};
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// Turned photos as the manager reports them: each one's folder, name and pending turns.
pub(crate) type Turned = [(FolderIx, String, u8)];

/// What the Library's turns need of the photo view, registered once where the window is wired
/// (`rotation_controls::wire`).
pub(crate) struct PhotoSide {
    /// The animated-GIF verdicts (the window's `gif_animated`).
    pub(crate) anim: Rc<RefCell<crate::tick::AnimatedGifs>>,
    /// The photo view's copy: each (folder, name, turns) its list holds gets that display turn, then its pictures are
    /// invalidated (see the header).
    pub(crate) mirror: Box<dyn Fn(&Turned)>,
}

thread_local! {
    static PHOTO: RefCell<Option<Rc<PhotoSide>>> = const { RefCell::new(None) };
    /// The last refusal said: its photo (folder and name, hashed) and when (`support::refusal_is_fresh`).
    static REFUSED: Cell<Option<(u64, usize, Instant)>> = const { Cell::new(None) };
}

/// The photo view's side, once (`rotation_controls::wire`).
pub(crate) fn wire_photo(side: PhotoSide) {
    PHOTO.with(|p| *p.borrow_mut() = Some(Rc::new(side)));
}

fn photo_side() -> Option<Rc<PhotoSide>> {
    PHOTO.with(|p| p.borrow().clone())
}

/// R and Shift+R by their keymap names (`rotcw`, `rotccw`): the quarter turns they ask for (positive is clockwise).
pub(crate) fn turn_of_action(action: &str) -> Option<i32> {
    match action {
        "rotcw" => Some(1),
        "rotccw" => Some(-1),
        _ => None,
    }
}

/// A tile's photo is a PROVEN animated GIF: the Library menu's single Rotate row is dimmed exactly then, as the photo
/// view's (`AnimatedGifs::is_named`).
pub(crate) fn proven_animated(folder: FolderIx, name: &str) -> bool {
    photo_side().is_some_and(|s| s.anim.borrow().is_named(folder, name))
}

/// The photos one pass turned: their folder, their name and their new turns.
fn turned_photos(marked: &Marked) -> Vec<(FolderIx, String, u8)> {
    marked.turned.iter().filter_map(|(key, turned)| {
        let node = marked.source().folders().get(&key.folder)?;
        Some((node.record.folder, node.record.name(key.row as usize).to_owned(), turned.after))
    }).collect()
}

/// THE PHOTO VIEW'S COPY of the turns a pass changed (see the header): only while its list spans several folders
/// (a list of one folder takes its folder back with the turns when the photo view is shown again,
/// `library_persistence::resume_photo`). The caller holds no borrow of the roll: the invalidation writes into it.
pub(crate) fn shown(marked: &Marked) {
    if !marked.turned.is_empty() {
        show_turn_values(&turned_photos(marked));
    }
}

/// [`shown`] for turns read from the journal by folder and name (a Library Apply or Discard, `library_rotations.rs`).
pub(crate) fn show_turn_values(turned: &Turned) {
    if turned.is_empty() || !crate::library_open::marks_through_library() {
        return;
    }
    if let Some(side) = photo_side() {
        (side.mirror)(turned);
    }
}

/// One action's receipts: the photo view's copy, then P6's notice for the folders that refused.
fn received(marked: &Marked, notices: &RefCell<Vec<NotifEntry>>) {
    shown(marked);
    if let Some(words) = library_marks::refused_turn_words(&marked.refused) {
        notices.borrow_mut().push(NotifEntry::warn(words, Instant::now()));
    }
}

/// The photo view's verdict for one bound photo, by the door asking (`RotDoor::One`: one photo; `Selection`: a member
/// of a selection), remembered by its folder and name.
fn verdict(photo: &MarkPhoto<'_>, door: RotDoor, cloud: &dyn Fn(&std::path::Path) -> bool) -> RotVerdict {
    let node = photo.node();
    let row = photo.key().row as usize;
    let shot = node.record.shot(&node.path, row);
    let anim = photo_side().map_or_else(Rc::default, |s| s.anim.clone());
    crate::gif_rotate_verdict_named(&shot, node.record.folder, node.record.name(row), &anim, door, cloud)
}

/// The photo view's refusal for one photo (`subject`: its short name when it is not the outlined one), said once a
/// second for the same photo (the photo view's rule for a held key).
fn refuse(app: &MainWindow, verdict: RotVerdict, who: (FolderIx, &str), subject: Option<&str>) {
    use std::hash::{Hash, Hasher};
    // Every answer named, as the photo view's door names them: "couldn't check" is the honest sentence for a GIF
    // that could not be read, never "animated".
    let base = match verdict {
        RotVerdict::Animated => support::ANIMATED_ROTATE_REFUSAL,
        RotVerdict::Unreadable | RotVerdict::CloudOnly => support::ANIMATED_ROTATE_UNREADABLE,
        RotVerdict::Turn => return,
    };
    crate::log_event(&format!("rotate (Library): refused — {}", if verdict == RotVerdict::Animated {
        "an animated GIF (the playback lane has no rotation)" } else { "a GIF that could not be checked" }));
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    who.hash(&mut hasher);
    let photo = hasher.finish();
    let now = Instant::now();
    let window = Duration::from_millis(support::REFUSAL_REPEAT_MS);
    if support::refusal_is_fresh(REFUSED.get(), photo, 0, now, window) {
        REFUSED.set(Some((photo, 0, now)));
        choice::say(app, &support::refusal_with_subject(base, subject));
    }
}

/// ONE photo: the photo view's one-photo verdict, then ONE turn. `named`: the photo is not the outlined one (a menu on
/// another tile): the refusal and the turn say its name.
fn turn_one(app: &MainWindow, selection: &MarkSelection, quarter: i32, named: bool,
    notices: &RefCell<Vec<NotifEntry>>) -> Option<Marked> {
    let photo = selection.photos().next()?;
    let node = photo.node();
    let row = photo.key().row as usize;
    let subject = named.then(|| node.record.shot(&node.path, row).seq_stem());
    let verdict = verdict(&photo, RotDoor::One, &falcon_decode::file_is_cloud_placeholder);
    if verdict != RotVerdict::Turn {
        refuse(app, verdict, (node.record.folder, node.record.name(row)), subject.as_deref());
        return None;
    }
    let marked = library_marks::turn(selection, quarter, false)?;
    received(&marked, notices);
    if let Some(subject) = subject.filter(|s| !s.is_empty() && !marked.turned.is_empty()) {
        choice::say(app, &support::edit_on_subject("Rotated", &subject));
    }
    Some(marked)
}

/// A SELECTION, as the photo view's plural door: each member's verdict by the selection door (an animated GIF, one that
/// could not be checked and an unchecked one still only in the cloud are skipped and counted), ONE turn of the rest
/// (one Undo), and the photo view's counted sentence.
pub(super) fn turn_group(app: &MainWindow, selection: MarkSelection, quarter: i32,
    notices: &RefCell<Vec<NotifEntry>>) -> Option<Marked> {
    turn_group_with(app, selection, quarter, notices, &falcon_decode::file_is_cloud_placeholder)
}

/// [`turn_group`] with the cloud placeholder check given, so a row can stand a real file in for a cloud-only one and
/// show that the selection never reads it (the photo view's `gif_rotate_verdict_with` precedent).
pub(super) fn turn_group_with(app: &MainWindow, mut selection: MarkSelection, quarter: i32,
    notices: &RefCell<Vec<NotifEntry>>, cloud: &dyn Fn(&std::path::Path) -> bool) -> Option<Marked> {
    let targets = selection.keys().len();
    if targets == 0 {
        return None; // Months and Years with the panel closed (P14), or every chosen photo has left the roll's order
    }
    let (mut animated, mut unreadable, mut in_cloud) = (0usize, 0usize, 0usize);
    selection.retain(|photo| match verdict(&photo, RotDoor::Selection, cloud) {
        RotVerdict::Turn => true,
        RotVerdict::Animated => { animated += 1; false }
        RotVerdict::Unreadable => { unreadable += 1; false }
        RotVerdict::CloudOnly => { in_cloud += 1; false }
    });
    let marked = if selection.keys().is_empty() { None } else { library_marks::turn(&selection, quarter, true) };
    if let Some(marked) = &marked {
        received(marked, notices);
    }
    let turned = marked.as_ref().map_or(0, |m| m.turned.len());
    // Nothing turned only because folders refused (their notice says so): no "Nothing rotated", as a group mark says no
    // "already ..." there.
    if turned == 0 && animated + unreadable + in_cloud == 0 && marked.as_ref().is_some_and(|m| !m.refused.is_empty()) {
        return marked;
    }
    let cw = quarter > 0;
    choice::say(app, &support::bulk_rotate_sentence(turned, cw, animated, unreadable, in_cloud));
    crate::log_event(&format!(
        "bulk-rotate (Library): {} ({targets} targets)",
        support::bulk_rotate_sentence_english(turned, cw, animated, unreadable, in_cloud) // logs stay English
    ));
    marked
}

/// R or Shift+R in the Library (see the header): the selection, else the outlined photo.
pub(crate) fn turn_key(app: &MainWindow, roll: &Rc<RefCell<RollView>>, quarter: i32,
    notices: &RefCell<Vec<NotifEntry>>) -> Option<Marked> {
    let asker = choice::Asker::of_keys(app);
    let group = roll.try_borrow_mut().ok()?.group_target(app, asker);
    if let Some(selection) = group {
        return turn_group(app, selection, quarter, notices);
    }
    let target = roll.try_borrow_mut().ok()?.key_target(app)?;
    turn_one(app, &target, quarter, false, notices)
}

/// A menu's Rotate row: `group` (a counted row) turns the selection its asker sees, else the menu's photo, named when
/// it is not the outlined one.
pub(super) fn menu_turn(app: &MainWindow, photo: &MarkSelection, outlined: bool, group: Option<MarkSelection>,
    quarter: i32, notices: &RefCell<Vec<NotifEntry>>) {
    match group {
        Some(selection) => { turn_group(app, selection, quarter, notices); }
        None => { turn_one(app, photo, quarter, !outlined, notices); }
    }
}

/// One turning action of the photo view on a list of several folders (`rotation_controls.rs`: R or Shift+R, a menu's
/// row, on one photo or the armed selection, after the photo view's own gates and its GIF check): the positions bound by
/// the marks' binder, ONE turn through the manager (its one history stamp: no photo-view entry is pushed), the photo
/// view's copy from the receipts, P6's notice. `None`: no roll, no shown or installed list, or no manager.
pub(crate) fn photo_view_turn(shots: &std::sync::Mutex<crate::identity::LiveList>, store: &crate::review_store::ReviewStore,
    positions: &[usize], quarter: i32, group: bool, notices: &RefCell<Vec<NotifEntry>>) -> Option<Marked> {
    let roll = super::marks::window_roll()?;
    let selection = super::marks::bind_positions(&roll, shots, store, positions)?;
    let marked = library_marks::turn(&selection, quarter, group)?;
    received(&marked, notices);
    Some(marked)
}

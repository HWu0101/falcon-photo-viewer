//! THE MAC'S MENU BAR WHILE THE LIBRARY IS SHOWN (the owner, 7 December 2026: "In the Library, the menu bar's Flag,
//! Reject, Rate, Move to Trash, Copy and Zoom items act on the photo hidden behind the Library, not on the photos chosen
//! in the Library"; answered "fix all 6"; and of what the rows may refuse: "DO NOT ADD UNNECESSARY RESTRICTIONS!"). The
//! bar uses the Library's actions. Flag and Reject follow the displayed word, and empty clears are silent
//! (`menubar_model::library_route`).
//!
//! - **What the rows speak of and which are available** ([`menu_bar_target`], read by the macOS tick into
//!   `MenuSnapshot::library`): while a tile's right-click menu is open, that menu's photos and its own rows' answers
//!   (`photo_menu::command_acts`: the gates and the row a command reaches there, the same function the press runs);
//!   else the photos the keys act on: the chosen photos as the keys see them (`choice::Asker::of_keys`; on Months and
//!   Years with the Review panel closed, nothing), else the outlined photo (never on a card), with the keys' own gates
//!   (a dialog; for Delete and Undo `popup-open`: a dialog, a right-click menu, the Sort menu, a title bar row's menu or
//!   list, or the events panel, and for Delete a photo still opening; a text field being typed in stops them all).
//!   Sync ratings to XMP is the Review panel's switch, lit whenever its press acts (`xmp_catch_up::row_acts`: no dialog;
//!   no field typed in), whatever the keys' photos and whether or not the photo view behind has a photo or is opening
//!   one. The rows of the view of one photo (Zoom 1:1, Photo Grid, Filmstrip) are lit when there is a photo to open
//!   (`RollView::row_photos`: the outlined photo, else a chosen one, on every cut: also on Months and Years with the
//!   Review panel closed, where the keys see no choice), no dialog is up and nothing is typed in the Folders panel's
//!   search field, in the Library's full screen too (there Photo Grid and Filmstrip open the photo, leave full screen and
//!   show their grid or filmstrip: `view_rows::act`; the owner, 13 December 2026, question 9, answer B). Compare A|B is lit when the Library's list holds the two photos its Compare needs: it always
//!   has a photo to open (`RollView::compare_photos`, `roll_view_rows.rs`). Zoom to Fit and the info panel row are
//!   greyed in the Library, its full view included (`ViewRow::off_in_library`).
//!   Copy acts whenever the keys have a photo (a menu open: its row that wears the copy key). A lone outlined photo out
//!   of view acts: the first press brings it into view. In view only stars 1–5 depend on what the tile shows for
//!   enablement. Clear Rating and Unmark can clear saved marks before they appear on the tile.
//!   The chosen photos' titles and checks follow their folders' saved
//!   values, from an open editing session's memory, else read from the folder's review data OFF the window's thread
//!   ([`Reading`]); until that reading is in, a photo counts as its tile shows it (as the bar's words were before the
//!   reading existed), and the bar follows when it arrives. Reading the rows changes nothing in the Library (no choice is
//!   synced, no session opened or relisted). The chosen photos are listed and their values read only when the roll,
//!   its listing, the choice, who asks or a mark changed, and what the rows say of them is worked out then and once
//!   more when the reader's answer is taken in; a tick with none of these changed compares those few stamps and reads
//!   the kept answer, with nothing walked or allocated for the chosen photos (`reading_for`). The rest (the outline, an
//!   open menu, the gates, a photo to open) is read on every tick.
//! - **A command** ([`menu_bar_command`]): an open tile menu takes its own rows before this
//!   (`frame_control::route_native_context_command`); then a mark uses the keys' targets (`roll_marks::mark_key`), a Rotate
//!   row R or Shift+R (`roll_turns::turn_key`), each behind the key's gate (`modal-open`: `keyboard.rs`); Move to Trash
//!   is the Delete key's arm verbatim (`main_window.slint`: one press a hold, nothing with the events panel open, an
//!   open menu on a roll tile presses its own Delete row, else `library-delete-key`); Undo is Ctrl+Z's arm (nothing with
//!   a menu or panel open, else `undo`); Reveal reveals the keys' photos (`clipboard::reveal_photos`: several folders are
//!   asked about first); a Sort row is the title bar's sort menu's row (`sort-pick`, `sort-dir-pick`, which state their
//!   own gates); Sync ratings to XMP calls the switch's one callback (`toggle-xmp-sync`); a row of the view of one photo
//!   opens its photo in the photo view and is done there (`roll_view_rows::open_row`); Copy is the Library's Ctrl+C
//!   (`library-copy-key`: the keys' photos copied as the photo view copies them). With the photo view shown nothing here
//!   runs.
use super::*;
use crate::{
    menubar_model::{self as mm, LibraryBar, LibraryRoute, LibraryTarget},
    photo_menu,
    review_store::Review,
    roll_model::MarkSelection,
    tick::NotifEntry,
};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::mpsc;

/// What the chosen photos' facts were worked out for: the roll, its shown listing, the choice's revision, who asks, and
/// the marks.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Worked {
    roll: usize,
    shown: usize,
    revision: u64,
    asker: choice::Asker,
    marks: u64,
}

/// THE CHOSEN PHOTOS AS THE KEYS SEE THEM, and their values as far as they are read: worked out once a change
/// ([`Worked`]), their saved values filled in by the reader's answer, and what the rows speak of kept ([`Self::target`]),
/// so that a tick with nothing changed reads it and walks nothing.
struct Reading {
    at: Worked,
    /// Something is chosen (the choice's own count, any folder).
    chosen: bool,
    /// The chosen photos the keys act on: the choice in the shown order, when the asker sees it (0: nothing to act on).
    n: usize,
    marks: Vec<u8>,
    ratings: Vec<i32>,
    /// What the rows speak of: the count, the direction of Flag and Reject and the uniform rating, from `marks` and
    /// `ratings` as they were last filled in ([`Self::settle`]).
    target: LibraryTarget,
    /// The reader's ask whose answer is awaited (`None`: every value is in).
    awaited: Option<u64>,
}

impl Reading {
    /// Works out [`Self::target`] from the values in (a list of the chosen photos' places, then the two marks' and the
    /// rating's passes over their values), only when they or their values changed (the reading made again, or the
    /// reader's answer taken in).
    fn settle(&mut self) {
        walked();
        self.target = if self.n == 0 {
            LibraryTarget::Nothing
        } else {
            let all: Vec<usize> = (0..self.n).collect();
            LibraryTarget::Group {
                n: self.n,
                flag_sets: crate::support::bulk_mark_sets(&all, &self.marks, crate::MARK_FLAG),
                reject_sets: crate::support::bulk_mark_sets(&all, &self.marks, crate::MARK_REJECT),
                uniform: crate::support::uniform_rating(&all, &self.ratings).unwrap_or(-1),
            }
        };
    }
}

#[cfg(test)]
thread_local! {
    /// How many times the reading has worked out the chosen photos' summary (the rows count them: none on a tick with
    /// nothing changed).
    static WALKS: Cell<u64> = const { Cell::new(0) };
}

/// One working-out of the chosen photos' summary ([`Reading::settle`]; counted for the rows; nothing in the app).
fn walked() {
    #[cfg(test)]
    WALKS.with(|w| w.set(w.get() + 1));
}

/// How many times the bar's reading has worked out the chosen photos' summary on this thread.
#[cfg(test)]
pub(crate) fn walks() -> u64 {
    WALKS.with(Cell::get)
}

/// One folder's photos whose saved values are on disk: its folder, and each photo's place in the reading and its name.
type Ask = (u64, Vec<(PathBuf, Vec<(usize, String)>)>);
/// The reader's answer to an ask: its stamp, and each photo's place with its saved values (`None`: the folder's review
/// data cannot be read; the photo keeps what its tile shows, as `roll_choice::group_values` counts a refusing folder).
type Answer = (u64, Vec<(usize, Option<Review>)>);

/// The reader: one thread, started at its first ask, kept for the window's life; an ask that a newer one overtook is
/// dropped unread.
struct Reader {
    ask: mpsc::Sender<Ask>,
    answers: mpsc::Receiver<Answer>,
}

thread_local! {
    static READING: RefCell<Option<Reading>> = const { RefCell::new(None) };
    /// Steps each time the roll's marks change (`RollView::marked`).
    static MARKS: Cell<u64> = const { Cell::new(0) };
    /// The asks' stamps.
    static ASKS: Cell<u64> = const { Cell::new(0) };
    /// The last answer, for a tick that finds the roll borrowed.
    static LAST: Cell<Option<LibraryBar>> = const { Cell::new(None) };
    static READER: RefCell<Option<Reader>> = const { RefCell::new(None) };
}

/// The roll's marks changed (`RollView::marked`: every mark, turn, Undo and Redo the roll's badges follow).
pub(super) fn marks_changed() {
    MARKS.with(|m| m.set(m.get().wrapping_add(1)));
}

/// One folder's saved values for these photos, as an editing session takes them when it opens: its review data through
/// the same read (`review_peek::writable_peek`: the newest unsaved bytes, else the file; a review file only in the cloud
/// is refused before it is opened, never downloaded) and the same rule (`review_file::apply_selection`: a photo the file
/// does not name has no mark, reject wins over flag). No photo file is read.
fn read_folder(dir: &std::path::Path, photos: &[(usize, String)]) -> Vec<(usize, Option<Review>)> {
    use crate::review_peek::ReviewPeek;
    let map = match crate::review_peek::writable_peek(dir) {
        Ok(ReviewPeek::Known { snapshot, .. }) => Some(snapshot.photos),
        Ok(_) => Some(Default::default()),
        Err(_) => None,
    };
    photos.iter().map(|(i, name)| {
        let saved = map.as_ref().map(|m| m.get(name).map_or(Review { rating: 0, mark: 0 }, |sel| Review {
            rating: i32::from(sel.rating.min(5)),
            mark: if sel.reject { crate::MARK_REJECT } else if sel.flag { crate::MARK_FLAG } else { 0 },
        }));
        (*i, saved)
    }).collect()
}

fn ask_reader(ask: Ask) {
    READER.with(|r| {
        let mut r = r.borrow_mut();
        if r.is_none() {
            let (ask_tx, ask_rx) = mpsc::channel::<Ask>();
            let (answer_tx, answer_rx) = mpsc::channel::<Answer>();
            let started = std::thread::Builder::new().name("falcon-menubar-marks".into()).spawn(move || {
                while let Ok(mut next) = ask_rx.recv() {
                    while let Ok(newer) = ask_rx.try_recv() { next = newer; }
                    let (stamp, folders) = next;
                    let values = folders.iter().flat_map(|(dir, photos)| read_folder(dir, photos)).collect();
                    if answer_tx.send((stamp, values)).is_err() { return; }
                }
            });
            if started.is_err() {
                crate::support::log_event("menubar: the reader of saved marks could not start; the bar counts the tiles' marks");
                return;
            }
            *r = Some(Reader { ask: ask_tx, answers: answer_rx });
        }
        if let Some(reader) = r.as_ref() {
            let _ = reader.ask.send(ask);
        }
    });
}

/// Takes in the reader's answers (none waiting: nothing), the awaited one into the reading.
fn take_answers(wait: Option<std::time::Duration>) {
    let answers: Vec<Answer> = READER.with(|r| {
        let r = r.borrow();
        let Some(reader) = r.as_ref() else { return Vec::new() };
        let mut out: Vec<Answer> = wait.and_then(|d| reader.answers.recv_timeout(d).ok()).into_iter().collect();
        out.extend(reader.answers.try_iter());
        out
    });
    READING.with(|r| {
        let mut r = r.borrow_mut();
        let Some(reading) = r.as_mut() else { return };
        for (stamp, values) in answers {
            if reading.awaited != Some(stamp) { continue; }
            for (i, value) in values {
                if let (Some(v), true) = (value, i < reading.n) {
                    reading.marks[i] = v.mark;
                    reading.ratings[i] = v.rating;
                }
            }
            reading.awaited = None;
            reading.settle();
        }
    });
}

/// The reading for `at`: whether something is chosen and what the rows speak of. Worked out again only when `at` changed
/// (the chosen photos walked, their values from what is in memory now, the rest asked of the reader); else the kept
/// answer, read with a few comparisons and nothing walked or allocated.
fn reading_for(at: Worked, snapshot: &RollSnapshot, chosen: &choice::Choice) -> (bool, LibraryTarget) {
    READING.with(|r| {
        let mut r = r.borrow_mut();
        if r.as_ref().is_none_or(|x| x.at != at) {
            *r = Some(work_out(at, snapshot, chosen));
        }
        let reading = r.as_ref().expect("made above");
        (reading.chosen, reading.target)
    })
}

fn work_out(at: Worked, snapshot: &RollSnapshot, chosen: &choice::Choice) -> Reading {
    let mut reading = Reading { at, chosen: !chosen.is_empty(), n: 0, marks: Vec::new(), ratings: Vec::new(),
        target: LibraryTarget::Nothing, awaited: None };
    if !reading.chosen || !at.asker.sees(snapshot) {
        return reading;
    }
    let group: MarkSelection = snapshot.chosen_marks(chosen);
    reading.n = group.keys().len();
    // What the editing sessions open now hold (read only), else what the tile shows until the reader answers.
    let held = crate::library_persistence::sessions()
        .and_then(|s| s.try_borrow().ok().map(|s| s.values_held(&group)))
        .unwrap_or_else(|| vec![Some(None); reading.n]);
    let mut on_disk: Vec<(PathBuf, Vec<(usize, String)>)> = Vec::new();
    for (i, photo) in group.photos().enumerate() {
        let node = photo.node();
        let row = photo.key().row as usize;
        let r = match held.get(i).copied().flatten() {
            Some(Some(v)) => v,
            held_here => {
                if held_here.is_none() {
                    let name = node.record.name(row).to_owned();
                    match on_disk.iter_mut().find(|(dir, _)| dir.as_path() == node.path.as_path()) {
                        Some((_, photos)) => photos.push((i, name)),
                        None => on_disk.push((node.path.to_path_buf(), vec![(i, name)])),
                    }
                }
                super::marks::review_of(node.record.marks(row))
            }
        };
        reading.marks.push(r.mark);
        reading.ratings.push(r.rating);
    }
    reading.settle();
    if !on_disk.is_empty() {
        let stamp = ASKS.with(|a| { a.set(a.get().wrapping_add(1)); a.get() });
        reading.awaited = Some(stamp);
        ask_reader((stamp, on_disk));
    }
    reading
}

/// The photos the keys act on now ([`RollView::keys_photos`]): what the rows speak of, how many, and for one outlined
/// photo whether its tile is wholly in view.
struct Keys {
    target: LibraryTarget,
    count: usize,
    in_view: bool,
}

const NO_KEYS: Keys = Keys { target: LibraryTarget::Nothing, count: 0, in_view: true };

impl RollView {
    /// The photos the Library's keys act on now, read only (the choice as the roll's own frame last projected it).
    fn keys_photos(&self, app: &MainWindow) -> Keys {
        let asker = choice::Asker::of_keys(app);
        let Some(s) = self.session.as_ref() else { return NO_KEYS };
        let Some(snapshot) = s.shown.as_ref() else { return NO_KEYS };
        let at = Worked {
            roll: self.cancelled,
            shown: Arc::as_ptr(snapshot) as usize,
            revision: s.choice.revision(),
            asker,
            marks: MARKS.with(Cell::get),
        };
        let (chosen, target) = reading_for(at, snapshot, &s.choice);
        if chosen {
            let count = match target { LibraryTarget::Group { n, .. } => n, _ => 0 };
            return Keys { target, count, in_view: true };
        }
        let Some((snapshot, rank, in_view)) = self.outline(app) else { return NO_KEYS };
        let Some(photo) = snapshot.file_photos().nth(rank) else { return NO_KEYS };
        Keys { target: LibraryTarget::One { bits: photo.node().record.marks(photo.key().row as usize) }, count: 1, in_view }
    }
}

/// The rows an open menu takes (`menubar_model::context_action`), by the command ids `menu-action` knows them by.
const MENU_ROWS: [(i32, &str); 12] = [
    (mm::TAG_RATE1, "rate1"), (mm::TAG_RATE1 + 1, "rate2"), (mm::TAG_RATE1 + 2, "rate3"), (mm::TAG_RATE1 + 3, "rate4"),
    (mm::TAG_RATE5, "rate5"), (mm::TAG_RATE0, "rate0"), (mm::TAG_FLAG, "flag"), (mm::TAG_REJECT, "reject"),
    (mm::TAG_UNMARK, "unflag"), (mm::TAG_ROT_LEFT, "rotccw"), (mm::TAG_ROT_RIGHT, "rotcw"), (mm::TAG_COPY, "copy"),
];

fn bit(tag: i32) -> u32 {
    mm::library_bit(tag).unwrap_or(0)
}

/// What an open menu's rows speak of: its photos as its rows count them (the counted rows: the chosen photos, their
/// direction and rating as the menu worked them out at its open), else its one photo's marks as the menu shows them.
fn menu_target(f: &photo_menu::MenuFacts) -> LibraryTarget {
    match &f.roll {
        Some(r) if f.plural => LibraryTarget::Group {
            n: usize::try_from(r.count).unwrap_or(0),
            flag_sets: r.flag_sets,
            reject_sets: r.reject_sets,
            uniform: r.uniform,
        },
        _ => LibraryTarget::One {
            bits: u8::try_from(f.rating.clamp(0, 5)).unwrap_or(0) | if f.flag { 8 } else { 0 } | if f.reject { 16 } else { 0 },
        },
    }
}

/// Which rows a press of the KEYS' would act on, for the keys' photos `keys` (no menu open): the marks, turns and Copy
/// behind the keys' gate (no dialog), Delete behind its key's (no menu, panel or dialog, no photo still opening). One
/// photo's stars 1–5 act when its marks byte says the press changes something, or always
/// while its tile is out of view (the first press brings it in). Copy acts whenever there is a photo: with no kind of
/// file to copy it says so, as in the photo view.
fn key_acts(app: &MainWindow, keys: &Keys) -> u32 {
    let mut acts = 0;
    if app.get_modal_open() || keys.target == LibraryTarget::Nothing {
        return acts;
    }
    acts |= bit(mm::TAG_COPY) | bit(mm::TAG_RATE0) | bit(mm::TAG_UNMARK) | bit(mm::TAG_FLAG)
        | bit(mm::TAG_REJECT) | bit(mm::TAG_ROT_LEFT) | bit(mm::TAG_ROT_RIGHT);
    for tag in mm::TAG_RATE1..=mm::TAG_RATE5 {
        if let LibraryTarget::One { bits } = keys.target {
            let rating = i32::from(bits & 7);
            let n = tag - mm::TAG_RATE1 + 1;
            if keys.in_view && crate::support::same_key_clear_target(n, rating, app.get_same_key_clear()) == rating {
                continue;
            }
        }
        acts |= bit(tag);
    }
    if !app.get_popup_open() && !app.get_opening_photo() {
        acts |= bit(mm::TAG_TRASH);
    }
    acts
}

/// Which rows of the view of one photo a press would open a photo for, with no dialog: Zoom 1:1, Photo Grid and
/// Filmstrip, when there is a photo the rows open (in the Library's full screen too: there Photo Grid and Filmstrip open
/// the photo, leave full screen and show their grid or filmstrip, `view_rows::act`; the owner, 13 December 2026,
/// question 9, answer B)
/// (`RollView::row_photos`, `photos`); Compare A|B when the Library's list holds two photos (`RollView::compare_photos`,
/// `compare`: it always has a photo to open). Zoom to Fit and the info panel row never: they are switched off in the
/// Library (`ViewRow::off_in_library`).
fn open_acts(app: &MainWindow, photos: Option<usize>, compare: Option<usize>) -> u32 {
    if app.get_modal_open() {
        return 0;
    }
    let mut acts = 0;
    if photos.is_some() {
        acts |= bit(mm::TAG_ZOOM_11) | bit(mm::TAG_GRID) | bit(mm::TAG_FILM);
    }
    if compare.is_some_and(|n| n >= 2) {
        acts |= bit(mm::TAG_COMPARE);
    }
    acts
}

/// While the Library is shown, what the rows that act on photos speak of and which are available now (`None`:
/// the Library is not shown). See the header.
pub(crate) fn menu_bar_target(app: &MainWindow, roll: &RefCell<RollView>) -> Option<LibraryBar> {
    if !app.get_library_mounted() {
        READING.with(|r| r.borrow_mut().take());
        LAST.with(|l| l.set(None));
        return None;
    }
    take_answers(None);
    let (keys, opens, compare) = match roll.try_borrow() {
        Ok(view) => (view.keys_photos(app), view.row_photos(), view.compare_photos()),
        Err(_) => return Some(LAST.with(Cell::get).unwrap_or_default()),
    };
    let typing = app.get_folders_find_typing();
    let reveal = if keys.target == LibraryTarget::Nothing { 0 } else { keys.count };
    let mut acts = 0;
    if reveal > 0 && !app.get_modal_open() {
        acts |= bit(mm::TAG_REVEAL);
    }
    let menu_open = app.get_ctx_open() || app.get_sel_ctx_open();
    let target = match photo_menu::open_menu(app).filter(|_| menu_open) {
        Some((source, facts)) => {
            let live = app.get_menu_live();
            let takes = |id: &str| photo_menu::command_acts(app, source, &facts, &live, id) == Some(true);
            for (tag, id) in MENU_ROWS {
                if takes(id) { acts |= bit(tag); }
            }
            // The bar's Delete arm: nothing with the events panel open, else the menu's own Delete row.
            if !app.get_notif_open() && takes("delete") { acts |= bit(mm::TAG_TRASH); }
            if takes("undo") { acts |= bit(mm::TAG_UNDO); }
            if source.library() { menu_target(&facts) } else { LibraryTarget::Nothing }
        }
        None => {
            acts |= key_acts(app, &keys);
            // Ctrl+Z's arm: nothing with a menu or panel open (its step is `MenuSnapshot::undo`).
            if !app.get_popup_open() { acts |= bit(mm::TAG_UNDO); }
            keys.target
        }
    };
    // The sidecar switch: lit whenever its press acts (`xmp_catch_up::row_acts`), whatever the keys' photos; dark while
    // a field is typed in, as every row of the photo view that acts on photos (`MenuSnapshot::typing`).
    if crate::xmp_catch_up::row_acts(app) {
        acts |= bit(mm::TAG_XMP);
    }
    acts |= open_acts(app, opens, compare);
    if typing {
        acts = 0;
    }
    let bar = LibraryBar { target, acts, menu: menu_open, reveal };
    LAST.with(|l| l.set(Some(bar)));
    Some(bar)
}

/// Waits (at most `limit`) for the reader's answer to the reading's ask, and takes it in: a row reads the bar once the
/// saved values are in, as the window's timer does a few ticks later.
#[cfg(test)]
pub(crate) fn wait_for_the_reading(limit: std::time::Duration) -> bool {
    let end = std::time::Instant::now() + limit;
    while READING.with(|r| r.borrow().as_ref().is_some_and(|x| x.awaited.is_some())) {
        let left = end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() { return false; }
        take_answers(Some(left.min(std::time::Duration::from_millis(200))));
    }
    true
}

/// Whether the bar's reading waits for the reader (a row's check that the reading was asked).
#[cfg(test)]
pub(crate) fn reading_awaited() -> bool {
    READING.with(|r| r.borrow().as_ref().is_some_and(|x| x.awaited.is_some()))
}

/// A menu-bar command (`menubar_model::library_route`): `true` when it was the Library's (done here), `false` when it
/// takes its ordinary arm, which every command does while the photo view is shown. `repeated`: a held key
/// equivalent's repeat.
pub(crate) fn menu_bar_command(app: &MainWindow, roll: &Rc<RefCell<RollView>>, notices: &RefCell<Vec<NotifEntry>>,
    route: LibraryRoute, repeated: bool) -> bool {
    if !app.get_library_mounted() { return false; }
    match route {
        LibraryRoute::Ordinary => return false,
        // The Library's Ctrl+C with no menu open (an open menu took the command before this, as `menu-action("copy")`
        // does for the key).
        LibraryRoute::Copy => {
            if !app.get_modal_open() { app.invoke_library_copy_key(); }
        }
        LibraryRoute::Mark(ask) => {
            if !app.get_modal_open() { mark_key(app, roll, ask, notices); }
        }
        LibraryRoute::Turn(quarter) => {
            if !app.get_modal_open() { turn_key(app, roll, quarter, notices); }
        }
        LibraryRoute::Delete => {
            if !repeated && !app.get_notif_open() && !app.invoke_menu_action("delete".into(), true) && !app.get_popup_open() {
                app.invoke_library_delete_key();
            }
        }
        // Ctrl+Z's arm in the Library (an open menu took it before this, as `menu-action("undo")` does for the key).
        LibraryRoute::Undo => {
            if !app.get_popup_open() { app.invoke_undo(); }
        }
        LibraryRoute::Reveal => {
            if !app.get_modal_open() { reveal_keys_photos(app, roll); }
        }
        // The Review panel's switch, its one callback (`xmp_catch_up.rs`), as lit (`xmp_catch_up::row_acts`).
        LibraryRoute::Xmp => {
            if crate::xmp_catch_up::row_acts(app) { app.invoke_toggle_xmp_sync(); }
        }
        LibraryRoute::Open(row) => {
            if !app.get_modal_open() { super::view_rows::open_row(app, roll, row); }
        }
        LibraryRoute::Sort(pick) => {
            if !app.get_modal_open() {
                match pick {
                    mm::SORT_ASCENDING => app.invoke_sort_dir_pick(false),
                    mm::SORT_DESCENDING => app.invoke_sort_dir_pick(true),
                    method => app.invoke_sort_pick(method),
                }
            }
        }
    }
    true
}

/// Reveal on the photos the keys act on: the chosen photos as they see them, else the outlined photo (out of view: it
/// is brought into view and nothing is revealed, as a key's first press), one file each (its JPG, else its RAW), in the
/// roll's order, through the Library's reveal (`clipboard::reveal_photos`).
fn reveal_keys_photos(app: &MainWindow, roll: &Rc<RefCell<RollView>>) {
    let photos = roll.try_borrow_mut().ok().and_then(|mut v| {
        let group = v.group_target(app, choice::Asker::of_keys(app));
        group.or_else(|| v.key_target(app))
    });
    let Some(photos) = photos else { return };
    let shots: Vec<crate::Shot> = photos.photos().map(|p| p.node().record.shot(&p.node().path, p.key().row as usize)).collect();
    let paths = crate::support::reveal_paths(&shots.iter().collect::<Vec<_>>());
    if !paths.is_empty() {
        crate::clipboard::reveal_photos(app, paths);
    }
}

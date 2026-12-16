//! THE MENU ON A ROLL TILE (stage 5, part 1c): a right press on a tile of the Library's roll opens THE PHOTO MENU, the
//! same component a right press on a grid tile of the photo view opens (THE REFERENCE: `GridThumb.ctx`, the window's
//! `ctx-open` menu, `menu-action`, `clipboard::populate`). Nothing here draws; every word is the reference's own
//! function. Only while the Library is shown.
//!
//! - **The open** ([`wire`], `roll-tile-menu`): the roll's pointer layer says a right press with its point; when a TILE
//!   is there (never a card of Months or Years: the main session's D10), the tile is captured bound to the listing it
//!   was drawn from (`file_photos().nth(rank).for_mark()`, Codex's handoff 56), with its folder and name, the roll's
//!   session and the choice's revision; the menu's facts are built as the reference's populate builds them (the
//!   header, the rating and marks, the counted labels, the plural, the tile's membership, the copy rows) with the
//!   roll's selection facts (`photo_menu::RollFacts`) and handed to the photo menu's door (`photo_menu::open`, which
//!   writes them to the window) as `Source::LibraryTile`. The window then opens the menu at the pointer as the grid tile does. The press
//!   changes neither the selection nor the outline (the reference's right press changes neither).
//! - **The Review tile's menu over the Library** ([`wire`], `review-lib-menu`; `roll_review.rs`): a right press on a tile
//!   of the Review panel while the Library is shown opens THE REVIEW TILE'S MENU (`sel-ctx-open`, the reference's own
//!   component) on that tile's photo, captured and its facts built exactly as a roll tile's ([`RollView::menu_for`]),
//!   handed to the door as `Source::LibraryReviewTile`; its
//!   rows, its keys and its current-menu check are the ones below.
//! - **The plural rule**: the reference's. The menu acts on the clicked tile, or on the roll's selection when the
//!   tile is chosen and more than one photo is chosen (`ctx-plural`); a chosen tile in a selection of one asks for the
//!   rating as a group (`ctx-rate-armed`) while its other rows stay single, as the reference.
//! - **Whether the menu is still current** ([`stale`], `roll-menu-stale`): the roll's half of the window's ONE
//!   current-menu check (`context-stale`, `clipboard::wire_context_stale`). The menu is current while the Library is
//!   shown, the roll's session is the one it was opened on and the choice's revision is the one it was opened at.
//!   The window's timer asks it each tick (`clipboard::frame`), a row and a key ask it first, and a queued
//!   native command asks it. Each open takes a new context serial (`main.rs`'s, for those queued commands).
//! - **A row or a key** (`photo_menu::perform`, which every row's click and every key reach, as on the open folder):
//!   that check first (a menu whose roll or selection changed under it closes and does nothing), then its gates (a
//!   dialog or a shortcut capture: nothing, the menu stays), then the row's availability as the menu draws it, then the
//!   roll's handler here ([`RollRows`], the door's `photo_menu::LibraryRows`):
//!   - the marks: ONE photo through the SAME entry as the keys and the badges (`roll_marks::act_from`: the manager,
//!     the badges, one Undo record), each toggle starting FROM THE VALUE THE MENU SHOWS (`Opened::shown`, what the
//!     populate published: the saved value even while the tile's badge data is not read yet; the reference's rows
//!     read `ctx-rating` the same way), with the reference's "— NAME" sentence when the photo is not the OUTLINED one
//!     (`note_offscreen_edit`'s words through the roll's voice); the selection through the keys' group entry
//!     (`choice::group_mark`: one action, one Undo, the counted sentences, the rating question);
//!   - Rotate right and Rotate left: the menu's photo, or the selection on the counted rows, through the keys' entry
//!     (`roll_turns.rs`: the photo view's GIF check, one action, one Undo, the photo view's words, "Rotated — NAME" when
//!     the photo is not the outlined one); the single row is dimmed for a PROVEN animated GIF only, as the photo view's;
//!   - Undo and Redo: the Library's (`undo` / `redo`, as Ctrl+Z / Ctrl+Y in the Library), called by `perform`;
//!   - Select / Deselect (the captured photo's Ctrl-click toggle), Select all and Clear selection (the roll's
//!     `choose_all_for` and `choose_none_for`, with the Restore pill), each as the menu's asker;
//!   - **who asks** (`Opened::asker`, `choice::Asker`): a roll tile's menu asks as the roll; the Review tile's menu over
//!     the Library asks as a panel tile, so on Months and Years (where only that menu opens) its counted rows act on the
//!     roll's selection as on Days: Select / Deselect, Select all, Clear selection and its Restore, the group marks, the
//!     group rating and its question's [Yes], the plural Reveal (the owner, 24 November 2026: "4B");
//!   - Reveal in Explorer: the photo's file (JPG, else RAW), or on the counted row the chosen photos' files, through
//!     the Library's reveal (`clipboard::reveal_photos`): one folder is shown at once, several folders are asked
//!     about first (the owner, 7 December 2026), then the file manager is asked once for each;
//!   - "Open in Photo View" (a row of the Review tile's menu over the Library only: the owner, 17 November 2026): the
//!     photo opens in the photo view through the photo's own way into the opening engine (`roll_open::open_review_mark`);
//!   - "Compare — send to A (left)" and "… to B (right)" (the owner, 27 November 2026; both menus, available while the
//!     shown list holds two photos): the menu's photo opens in the photo view through the same way into the engine,
//!     carrying the pair to its landing (`roll_open::open_to_compare`), where it becomes the photo view's A/B compare,
//!     the menu's photo in the row's half. The other half ([`RollView::menu_compare`]; the owner's "two chosen photos
//!     become A and B", as the main session read it): the other chosen photo when exactly two are chosen and the
//!     menu's photo is one of them, else the next photo of the shown list (the previous one at its end: the photo
//!     view's rule, the owner's "a, the next photo" of 11 November 2026);
//!   - "Delete this photo…" and "Delete N photos…" (the brief LIBFILES, 27 November 2026): the menu's photo, or the
//!     selection its asker sees on the counted row, is handed to the Library's delete question
//!     (`library_file_ops::ask_delete`), which counts it in every folder and always asks; the Del key with no menu open
//!     asks the same of the chosen photos, else of the outlined photo ([`delete_key`]);
//!   - Immersive and View EXIF (Zoom to fit and the info panel row are greyed over the Library: the owner, 13
//!     December 2026, answer 16) (the owner, 7 December 2026: "each of the others belongs
//!     to the view of one photo, so choosing it opens the outlined photo in that view and does it there"): the menu's
//!     photo opens in the photo view through the same way into the engine as a click on its tile, and the row is done
//!     there once it has landed, through the photo view's own row (`roll_open::open_for_row`, `view_rows.rs`); View EXIF
//!     places its panel for the right press's point of the window, as the photo view's row does, and is lit and opens
//!     the right-clicked photo also when that photo is one of several chosen photos (a roll tile and a Review tile); in
//!     the Library's full screen the Immersive row ("Exit immersive") leaves full screen and nothing else, as F does
//!     there (`photo_menu.rs`; the owner, 13 December 2026, question 10: "leaving full screen is simply leaving full
//!     screen, nobody asked for changing the view");
//!   - the three Copy rows (the owner, 7 December 2026: "Copy copies the chosen photos, or the outlined photo when none
//!     is chosen, as it copies the photo in the photo view"): the menu's photo's files, or on the counted rows the
//!     chosen photos' files its asker sees, of every folder together, through the photo view's copy
//!     (`clipboard::do_copy_kind`, `do_copy_kind_bulk`: the same files, the same words), each row its own kind; the
//!     copy key with the menu open presses the row that wears it, as in the photo view;
//!   - "Select new / edited" (the owner: "chooses those photos in the Library"): the photos new or edited since Falcon
//!     exported them, in every folder the Library shows, become the chosen photos once the folders' records are read
//!     off the window's thread (`roll_select_new.rs`).
//! - **Ctrl+C (Command+C) with no menu open** ([`copy_key`], `library-copy-key`, and the Mac menu bar's Copy row): the
//!   photo view's copy key on the keys' photos: the chosen photos as the keys see them, counted, else the outlined
//!   photo (also when its tile is out of view: it is copied at once and the roll does not move; the owner, 13 December
//!   2026, "for Ctrl+C, copy at once (option B)"), by the person's
//!   order of copies (`clipboard::copy_by_rank`).
use super::*;
use crate::{
    identity::FolderIx,
    library_marks::Marked,
    photo_menu,
    roll_model::MarkSelection,
    roll_open,
    support,
};
use slint::ComponentHandle;
use std::cell::RefCell;

/// What the menu was opened on: the tile bound to its listing, who it is, the marks the menu shows for it, and what
/// makes the menu still current.
struct Opened {
    photo: MarkSelection,
    who: (FolderIx, String),
    /// The photo's marks as the populate published them (`ctx-rating`, `ctx-flag`, `ctx-reject`), as a badge byte: a
    /// row's or a key's toggle starts from this, never from the record's byte (0 while the badge data is unread).
    shown: u8,
    roll: usize,
    revision: u64,
    /// Who the menu's rows ask as: the roll (a roll tile's menu) or a panel tile (the Review tile's menu, 4B).
    asker: choice::Asker,
}

/// The path "Copy path" copies for one photo of the roll (`clipboard::shot_path`: its JPG's, else its RAW's).
fn photo_path(p: &crate::roll_model::MarkPhoto<'_>) -> Option<String> {
    let shot = p.node().record.shot(&p.node().path, p.key().row as usize);
    crate::clipboard::shot_path(&shot).map(|path| path.display().to_string())
}

/// The copy rows' order of preference as Settings has it (`clipboard::copy_prefs_snapshot`, the same reading).
fn copy_prefs(app: &MainWindow) -> Vec<(u8, bool)> {
    use slint::Model;
    let m = app.get_copy_pref_model();
    (0..m.row_count()).filter_map(|i| m.row_data(i)).map(|r| (r.mode as u8, r.enabled)).collect()
}

impl RollView {
    /// The open: the tile at a point of the roll's element, its facts published (`None`: no tile, a card, no roll).
    fn menu_open(&mut self, app: &MainWindow, x: f64, y: f64, point: (f32, f32)) -> Option<Opened> {
        let (snapshot, item) = self.tile_at(app, x, y)?;
        if snapshot.cards() {
            return None;
        }
        let key = snapshot.photo_for_item(item)?;
        self.menu_for(app, &snapshot, key, photo_menu::Source::LibraryTile, point)
    }
    /// The menu's facts for one photo of the shown snapshot, handed to the photo menu's door with the menu's source: a
    /// roll tile's ([`Self::menu_open`]), or a tile's of the Review panel over the Library (`review-lib-menu`: that
    /// tile's menu is the Review tile's own, `sel-ctx-open`, with the same facts and the same rows' entry), with the open
    /// point its site handed over.
    fn menu_for(&mut self, app: &MainWindow, snapshot: &Arc<RollSnapshot>, key: crate::head_service::PhotoKey,
        source: photo_menu::Source, point: (f32, f32)) -> Option<Opened> {
        let rank = *snapshot.order.ranks.get(&key)?;
        let photo = snapshot.file_photos().nth(rank)?;
        let node = photo.node();
        let record = &node.record;
        let who = (record.folder, record.name(key.row as usize).to_owned());
        let shot = record.shot(&node.path, key.row as usize);
        let photo = photo.for_mark();
        let choosing = !app.get_modal_open() && !app.get_opening_photo();
        let roll = self.cancelled;
        let s = self.session.as_mut()?;
        s.choice.sync(snapshot);
        let n = s.choice.len();
        let armed = n > 0;
        let tile_selected = s.choice.contains(snapshot, key);
        let group = armed.then(|| snapshot.chosen_marks(&s.choice));
        let revision = s.choice.revision();
        // The open folder's populate's facts (`clipboard::populate`), the roll's photo for the open folder's.
        let (mv, rv) = choice::group_values(&photo);
        let (mark, rating) = (mv.first().copied().unwrap_or(0), rv.first().copied().unwrap_or(0));
        let shown = crate::library_marks::badge_bits(crate::review_store::Review { rating, mark });
        let prefs = copy_prefs(app);
        let f = support::ctx_populate_fields(Some(&shot), &prefs);
        let keys = group.as_ref().map_or(&[][..], |g| g.keys());
        let all: Vec<usize> = (0..keys.len()).collect();
        let (gm, gr) = group.as_ref().map_or_else(Default::default, choice::group_values);
        // The copy rows over the chosen photos (their words and their lit rows as the open folder's).
        let shots: Vec<crate::Shot> = group.as_ref().map_or_else(Vec::new, |g| g.photos()
            .map(|p| p.node().record.shot(&p.node().path, p.key().row as usize)).collect());
        let picked: Vec<&crate::Shot> = shots.iter().collect();
        let rows = support::bulk_copy_rows(&picked);
        // The counted Flag and Reject rows' direction: what the group's own values say a press would do (the Mac's menu
        // bar speaks of the menu's photos with the same two answers while the menu is open).
        let (flag_sets, reject_sets) = (support::bulk_mark_sets(&all, &gm, crate::MARK_FLAG), support::bulk_mark_sets(&all, &gm, crate::MARK_REJECT));
        let bulk_scoped = armed && tile_selected;
        let plural = bulk_scoped && n > 1;
        let agg = plural.then(|| support::ranked_copy_mode(&prefs, picked.iter().any(|s| s.jpg.is_some()),
            picked.iter().any(|s| s.has_raw && s.raw.is_some())));
        photo_menu::open(app, source, photo_menu::MenuFacts {
            // No photo of the open folder: the open folder's index and target are read by no row the Library offers
            // (Select, Rotate, Compare, Reveal and the rows of the view of one photo take the roll's branch), so they
            // are stated, not left from the last open.
            idx: -1,
            target: -1,
            header: support::ctx_menu_header(n, bulk_scoped, &shot.name).into(),
            rating,
            flag: mark & crate::MARK_FLAG != 0,
            reject: mark & crate::MARK_REJECT != 0,
            // The single Rotate row dims for a PROVEN animated GIF only, as the photo view's (`roll_turns.rs`).
            rotate_blocked: super::turns::proven_animated(who.0, &who.1),
            has_finished: f.has_finished,
            has_raw: f.has_raw,
            copy_fmt_label: f.copy_fmt_label.as_str().into(),
            rank_mode: match agg { Some(agg) => agg.map_or(-1, i32::from), None => f.rank_mode },
            // A delete "asks until a list has said" (`FolderRow::drive_asks` starts true): the roll has no drive's answer.
            delete_asks: true,
            tile_selected,
            plural,
            clear_sel_label: support::clear_selection_label(n).into(),
            bulk_flag_label: support::bulk_btn_label("Flag", "Unflag", n, flag_sets).into(),
            bulk_reject_label: support::bulk_btn_label("Reject", "Un-reject", n, reject_sets).into(),
            bulk_unmark_label: support::bulk_unmark_label(n).into(),
            bulk_copy_fin_label: rows.fin_label.as_str().into(),
            bulk_copy_raw_label: rows.raw_label.as_str().into(),
            bulk_copy_both_label: rows.both_label.as_str().into(),
            bulk_copy_fin_on: rows.fin_on,
            bulk_copy_raw_on: rows.raw_on,
            bulk_copy_both_on: rows.both_on,
            bulk_delete_label: support::bulk_delete_label(n, true).into(),
            bulk_rot_cw_label: support::bulk_rotate_label(n, true).into(),
            bulk_rot_ccw_label: support::bulk_rotate_label(n, false).into(),
            reveal_label: support::reveal_label(n).into(),
            rate_label: support::ctx_rate_label(plural, n).into(),
            // The row's plain words: no one folder's record decides it over the Library (a press reads every folder's).
            has_manifest: None,
            sel_new_label: support::select_new_edited_label(support::ManifestState::Ok).into(),
            // The roll's selection facts for the menu's rows.
            roll: Some(photo_menu::RollFacts {
                armed,
                count: n as i32,
                uniform: support::uniform_rating(&all, &gr).unwrap_or(-1),
                flag_sets,
                reject_sets,
                choose: choosing,
                photos: snapshot.order.photos.len(),
            }),
            point,
        });
        let asker = if source == photo_menu::Source::LibraryReviewTile { choice::Asker::PanelTile } else { choice::Asker::Roll };
        Some(Opened { photo, who, shown, roll, revision, asker })
    }
    /// Whether the menu is still about the roll and the selection it was opened on (a part of [`stale`]).
    fn menu_current(&mut self, opened: &Opened) -> bool {
        if self.cancelled != opened.roll { return false; }
        let Some(s) = self.session.as_mut() else { return false };
        if let Some(shown) = s.shown.clone() { s.choice.sync(&shown); }
        s.choice.revision() == opened.revision
    }
    /// Whether the captured photo is the outlined one (its folder and name in the shown snapshot).
    fn menu_outlined(&self, who: &(FolderIx, String)) -> bool {
        let Some((snapshot, key)) = self.locate_photo(who.0, &who.1) else { return false };
        self.session.as_ref().is_some_and(|s| s.current.rank(&snapshot) == snapshot.order.ranks.get(&key).copied())
    }
    /// THE COMPARE ROWS' PAIR: the captured photo in the shown snapshot, at its rank, goes to `half`; the other half takes
    /// the other chosen photo when exactly two photos are chosen and the captured photo is one of them, else the next
    /// photo of the shown list, or the previous one at its end. Both chosen photos must still belong to the list. `None`: the photo left, or the list holds fewer than two.
    fn menu_compare(&mut self, who: &(FolderIx, String), half: i32) -> Option<(Arc<RollSnapshot>, usize, roll_open::CompareAsk)> {
        let (snapshot, pressed) = self.locate_photo(who.0, &who.1)?;
        let rank = *snapshot.order.ranks.get(&pressed)?;
        let photos = &snapshot.order.photos;
        if photos.len() < 2 { return None; }
        let s = self.session.as_mut()?;
        s.choice.sync(&snapshot);
        let two = s.choice.len() == 2 && s.choice.contains(&snapshot, pressed);
        let other = if two {
            s.choice.keys(&snapshot).into_iter().find(|k| *k != pressed)?
        } else {
            *photos.get(rank + 1).or_else(|| photos.get(rank.checked_sub(1)?))?
        };
        Some((snapshot.clone(), rank, roll_open::CompareAsk { pressed, other, half }))
    }
    /// Select / Deselect: the captured photo's Ctrl-click toggle in the shown snapshot, while the menu's asker sees it
    /// (a roll tile's menu: not on the cards of Months and Years; the Review tile's: always, 4B).
    fn menu_toggle(&mut self, app: &MainWindow, who: &(FolderIx, String), asker: choice::Asker) {
        if app.get_modal_open() || app.get_opening_photo() { return; }
        let Some((snapshot, key)) = self.locate_photo(who.0, &who.1) else { return };
        if !asker.sees(&snapshot) || !snapshot.order.ranks.contains_key(&key) { return; }
        let Some(s) = self.session.as_mut() else { return };
        s.choice.sync(&snapshot);
        s.choice.toggle(&snapshot, key);
        self.chosen_changed(app);
    }
}

/// The reference's sentence for a menu edit on a photo that is not the current one (`note_offscreen_edit`): the
/// photo's `seq_stem` and what changed.
fn say_offscreen(app: &MainWindow, marked: &Marked) {
    let Some(&(key, before, after, _)) = marked.changed.first() else { return };
    let Some(node) = marked.source().folders().get(&key.folder) else { return };
    let name = node.record.shot(&node.path, key.row as usize).seq_stem();
    if name.is_empty() { return; }
    let text = if before.rating != after.rating {
        if after.rating >= 1 { support::rated_on_subject(after.rating, &name) } else { support::edit_on_subject("Rating cleared", &name) }
    } else {
        support::edit_on_subject(support::mark_verb(before.mark, after.mark), &name)
    };
    choice::say(app, &text);
}

/// These photos go to the Library's delete question (`library_file_ops.rs`), as places of the shown list and as the
/// marks' own selection (the question's "Mark as rejected"). Nothing when one of them is not in the shown list.
fn ask_delete(roll: &RefCell<RollView>, photos: MarkSelection) {
    let Some(shown) = roll.try_borrow().ok().and_then(|v| v.shown_snapshot()) else { return };
    let ranks: Vec<usize> = photos.keys().iter().filter_map(|key| shown.order.ranks.get(key).copied()).collect();
    if ranks.is_empty() || ranks.len() != photos.keys().len() {
        return;
    }
    crate::library_file_ops::ask_delete(crate::library_file_ops::DeleteAsk { shown, ranks, marks: photos });
}

/// THE DEL KEY IN THE LIBRARY with no menu open (`library-delete-key`; a menu's own Delete row takes the key first, as
/// in the photo view): the chosen photos as the keys see them (`Asker::of_keys`), else the outlined photo when its tile
/// is in view (the mark keys' target: a tile out of view is brought into view and nothing is asked). Never with a
/// dialog open.
pub(crate) fn delete_key(app: &MainWindow, roll: &Rc<RefCell<RollView>>) {
    if app.get_modal_open() || app.get_opening_photo() {
        return;
    }
    let target = roll.try_borrow_mut().ok().and_then(|mut v| {
        let group = v.group_target(app, choice::Asker::of_keys(app));
        group.or_else(|| v.key_target(app))
    });
    if let Some(photos) = target {
        ask_delete(roll, photos);
    }
}

/// The photo view's copy key over the Library (`library-copy-key`: Ctrl+C, Command+C, with no menu open; the Mac's menu bar
/// Copy row): the chosen photos as the keys see them (`Asker::of_keys`), counted as the photo view's armed selection,
/// else the outlined photo, in view or not (copied at once, the roll not moved: the owner, 13 December 2026, "for
/// Ctrl+C, copy at once (option B)"), through the photo view's copy key's body (`clipboard::copy_by_rank`). Never with a
/// dialog open.
pub(crate) fn copy_key(app: &MainWindow, roll: &Rc<RefCell<RollView>>, notices: &RefCell<Vec<NotifEntry>>) {
    if app.get_modal_open() {
        return;
    }
    let Ok(mut view) = roll.try_borrow_mut() else { return };
    let (photos, counted) = match view.group_target(app, choice::Asker::of_keys(app)) {
        Some(group) => (group, true),
        None => match view.outlined_target(app) {
            Some(one) => (one, false),
            None => return,
        },
    };
    drop(view);
    let shots: Vec<crate::Shot> = photos.photos().map(|p| p.node().record.shot(&p.node().path, p.key().row as usize)).collect();
    if shots.is_empty() {
        return; // the keys see no chosen photo (the cards of Months and Years): nothing to copy, as the mark keys
    }
    crate::clipboard::copy_by_rank(&copy_prefs(app), &shots.iter().collect::<Vec<_>>(), counted, notices);
}

/// "Mark as rejected", the delete question's middle choice over the Library: these photos get the reject mark through
/// the marks' own entry (one action, one Undo, the refused folders' notice).
pub(crate) fn mark_rejected(app: &MainWindow, roll: &Rc<RefCell<RollView>>, photos: &MarkSelection, notices: &RefCell<Vec<NotifEntry>>) {
    marks::act_from(app, roll, photos, 0, MarkAsk::Reject, false, notices);
}

/// THE ROLL'S HALF OF THE ONE CURRENT-MENU CHECK (`roll-menu-stale`; the photo view's half is its populate's stamp,
/// `clipboard::wire_context_stale`): the roll's menu is stale when the Library is no longer shown (the view that
/// opened it has left), when nothing is captured, or when the roll's session or the selection changed under it.
fn stale(app: &MainWindow, roll: &Rc<RefCell<RollView>>, opened: &RefCell<Option<Opened>>) -> bool {
    if !app.get_library_mounted() {
        return true;
    }
    let Ok(mut view) = roll.try_borrow_mut() else { return true };
    !opened.borrow().as_ref().is_some_and(|o| view.menu_current(o))
}

/// THE ROLL'S HANDLERS OF THE MENU'S ROWS (`photo_menu::LibraryRows`, registered with the door in [`wire`]): each
/// acts on what the menu captured ([`Opened`]). Whether a row acts at all (the current-menu check, a dialog or a
/// capture, the row's availability) is `photo_menu::perform`'s; these keep only their own guards.
struct RollRows {
    roll: Rc<RefCell<RollView>>,
    opened: Rc<RefCell<Option<Opened>>>,
    notices: Rc<RefCell<Vec<NotifEntry>>>,
}

impl RollRows {
    /// Who the open menu's rows ask as (`None`: nothing captured).
    fn asker(&self) -> Option<choice::Asker> {
        self.opened.borrow().as_ref().map(|o| o.asker)
    }
}

impl photo_menu::LibraryRows for RollRows {
    fn stale(&self, app: &MainWindow) -> bool {
        stale(app, &self.roll, &self.opened)
    }
    /// ONE photo through the SAME entry as the keys and the badges, from the marks the menu shows, with the
    /// reference's "— NAME" sentence when the photo is not the outlined one.
    fn mark(&self, app: &MainWindow, ask: MarkAsk, clear: bool) {
        let guard = self.opened.borrow();
        let Some(o) = guard.as_ref() else { return };
        let outlined = self.roll.try_borrow().is_ok_and(|v| v.menu_outlined(&o.who));
        if let Some(marked) = marks::act_from(app, &self.roll, &o.photo, o.shown, ask, clear, &self.notices) {
            if !outlined && !marked.changed.is_empty() { say_offscreen(app, &marked); }
        }
    }
    /// The selection through the keys' group entry (one action, one Undo, the counted sentences, the rating question).
    fn group_mark(&self, app: &MainWindow, ask: MarkAsk, clear: bool, via: support::BulkArmSource) {
        let Some(asker) = self.asker() else { return };
        let target = self.roll.try_borrow_mut().ok().and_then(|mut v| v.group_target(app, asker));
        if let Some(selection) = target { choice::group_mark_with(app, &self.roll, selection, ask, clear, via, asker, &self.notices); }
    }
    /// A Rotate row: the selection its asker sees on a counted row, else the menu's photo, named when it is not the
    /// outlined one (`roll_turns.rs`).
    fn turn(&self, app: &MainWindow, quarter_turns: i32, plural: bool) {
        let guard = self.opened.borrow();
        let Some(o) = guard.as_ref() else { return };
        let group = if plural { self.roll.try_borrow_mut().ok().and_then(|mut v| v.group_target(app, o.asker)) } else { None };
        if plural && group.is_none() { return; }
        let outlined = self.roll.try_borrow().is_ok_and(|v| v.menu_outlined(&o.who));
        super::turns::menu_turn(app, &o.photo, outlined, group, quarter_turns, &self.notices);
    }
    fn toggle(&self, app: &MainWindow) {
        let guard = self.opened.borrow();
        let Some(o) = guard.as_ref() else { return };
        if let Ok(mut view) = self.roll.try_borrow_mut() { view.menu_toggle(app, &o.who, o.asker); }
    }
    fn select_all(&self, app: &MainWindow) {
        let Some(asker) = self.asker() else { return };
        if let Ok(mut view) = self.roll.try_borrow_mut() { view.choose_all_for(app, asker); }
    }
    fn clear_selection(&self, app: &MainWindow) {
        let Some(asker) = self.asker() else { return };
        if let Ok(mut view) = self.roll.try_borrow_mut() { view.choose_none_for(app, asker); }
    }
    /// "Open in Photo View" (the Review tile's menu over the Library only): the menu's bound photo's way into the
    /// opening engine, as a double click on its tile of the panel (`roll_open::open_review_mark`: the menu holds its
    /// photo as a mark's target, resolved by owner and name in the shown roll).
    fn open_in_photo_view(&self, _app: &MainWindow) {
        let guard = self.opened.borrow();
        let Some(o) = guard.as_ref() else { return };
        let shown = self.roll.try_borrow().ok().and_then(|v| v.shown_snapshot());
        if let (Some(shown), Some(photo)) = (shown, o.photo.photos().next()) {
            crate::roll_open::open_review_mark(&shown, photo);
        };
    }
    /// A Compare row: the menu's photo opens in the photo view's A/B compare, in `half`, with its pair
    /// ([`RollView::menu_compare`]), through the photo's own way into the opening engine (`roll_open::open_to_compare`).
    fn compare(&self, _app: &MainWindow, half: i32) {
        let guard = self.opened.borrow();
        let Some(o) = guard.as_ref() else { return };
        let ask = self.roll.try_borrow_mut().ok().and_then(|mut v| v.menu_compare(&o.who, half));
        if let Some((shown, rank, ask)) = ask {
            roll_open::open_to_compare(&shown, rank, ask);
        }
    }
    /// A row of the view of one photo: the menu's photo (found again by folder and name in the shown roll; a photo that
    /// left opens nothing) opens in the photo view, as a click on its tile, carrying the row to its landing. Zoom to fit
    /// and the info panel row: nothing (greyed in the Library, `ViewRow::off_in_library`).
    fn open_for_row(&self, _app: &MainWindow, row: crate::view_rows::ViewRow) {
        if row.off_in_library() {
            return;
        }
        let guard = self.opened.borrow();
        let Some(o) = guard.as_ref() else { return };
        let at = self.roll.try_borrow().ok().and_then(|v| {
            let (shown, key) = v.locate_photo(o.who.0, &o.who.1)?;
            let rank = *shown.order.ranks.get(&key)?;
            Some((shown, rank))
        });
        if let Some((shown, rank)) = at {
            roll_open::open_for_row(&shown, rank, row);
        }
    }
    /// The photo's file (JPG, else RAW), or on the counted row the chosen photos' files its asker sees, in the roll's
    /// order, through the Library's reveal (`clipboard::reveal_photos`: one folder at once, several asked about first).
    fn reveal(&self, app: &MainWindow, plural: bool) {
        let guard = self.opened.borrow();
        let Some(o) = guard.as_ref() else { return };
        if plural {
            let target = self.roll.try_borrow_mut().ok().and_then(|mut v| v.group_target(app, o.asker));
            let Some(selection) = target else { return };
            let shots: Vec<crate::Shot> = selection.photos()
                .map(|p| p.node().record.shot(&p.node().path, p.key().row as usize)).collect();
            let paths = support::reveal_paths(&shots.iter().collect::<Vec<_>>());
            if !paths.is_empty() { crate::clipboard::reveal_photos(app, paths); }
        } else if let Some(p) = o.photo.photos().next() {
            let shot = p.node().record.shot(&p.node().path, p.key().row as usize);
            if let Some(path) = shot.jpg.or(shot.raw) { crate::clipboard::reveal_photos(app, vec![path]); }
        }
    }
    /// "Copy path": the menu's photo's path (its JPG's, else its RAW's: `clipboard::shot_path`), or on the counted row
    /// the selection's paths its asker sees, one a line in the roll's order, through the path copy's one body
    /// (`copy-paths`: the clipboard, "Path copied — …" or "3 paths copied", the failure's warning).
    fn copy_path(&self, app: &MainWindow, plural: bool) {
        let guard = self.opened.borrow();
        let Some(o) = guard.as_ref() else { return };
        let paths: Vec<String> = if plural {
            let target = self.roll.try_borrow_mut().ok().and_then(|mut v| v.group_target(app, o.asker));
            let Some(selection) = target else { return };
            selection.photos().filter_map(|p| photo_path(&p)).collect()
        } else {
            o.photo.photos().next().and_then(|p| photo_path(&p)).into_iter().collect()
        };
        if !paths.is_empty() {
            app.invoke_copy_paths(paths.join("
").into(), paths.len() as i32);
        }
    }
    /// A Copy row: the menu's photo's files of `kind`, or on the counted row the files of the chosen photos its asker
    /// sees, of every folder in one copy, through the photo view's copy rows' bodies (the same files, the same words).
    fn copy(&self, app: &MainWindow, kind: i32, plural: bool) {
        let guard = self.opened.borrow();
        let Some(o) = guard.as_ref() else { return };
        let shot = |p: crate::roll_model::MarkPhoto<'_>| p.node().record.shot(&p.node().path, p.key().row as usize);
        if plural {
            let target = self.roll.try_borrow_mut().ok().and_then(|mut v| v.group_target(app, o.asker));
            let Some(selection) = target else { return };
            let shots: Vec<crate::Shot> = selection.photos().map(shot).collect();
            crate::clipboard::do_copy_kind_bulk(&shots.iter().collect::<Vec<_>>(), kind, &self.notices);
        } else if let Some(p) = o.photo.photos().next() {
            crate::clipboard::do_copy_kind(&shot(p), kind, &self.notices);
        }
    }
    /// "Select new / edited", asked as the menu's site asks (`roll_select_new.rs`).
    fn select_new(&self, _app: &MainWindow) {
        let Some(asker) = self.asker() else { return };
        if let Ok(view) = self.roll.try_borrow() { view.select_new(asker); }
    }
    /// A Delete row: the selection its asker sees on the counted row, else the menu's photo.
    fn delete(&self, app: &MainWindow, plural: bool) {
        let guard = self.opened.borrow();
        let Some(o) = guard.as_ref() else { return };
        let photos = if plural { self.roll.try_borrow_mut().ok().and_then(|mut v| v.group_target(app, o.asker)) } else { Some(o.photo.clone()) };
        if let Some(photos) = photos {
            ask_delete(&self.roll, photos);
        }
    }
}

/// Wires the roll's side of the photo menu (once, where the roll is made, after the door's `photo_menu::wire`): the
/// open, the current-menu check and the handlers of the rows ([`RollRows`], kept by the door). `serial` is the window's context serial (`main.rs`: one number for every context menu opened, which a queued
/// native command carries): each open of the roll's menu takes a new one, as the photo view's populate does.
pub(crate) fn wire(app: &MainWindow, roll: &Rc<RefCell<RollView>>, notices: Rc<RefCell<Vec<NotifEntry>>>,
    serial: impl Into<crate::clipboard::ContextMenuSerial>) {
    let serial = serial.into();
    let opened: Rc<RefCell<Option<Opened>>> = Rc::new(RefCell::new(None));
    // The Review panel over the Library (`roll_review.rs`): a right press on one of its tiles opens the Review tile's
    // menu on that tile's photo, captured and published as a roll tile's (the same `opened`, so the one current-menu
    // check, every row and every key are the roll's). True: the menu may open.
    let (aw, r, o, s) = (app.as_weak(), roll.clone(), opened.clone(), serial.clone());
    app.on_review_lib_menu(move |idx, px, py| {
        let Some(app) = aw.upgrade() else { return false };
        let at = r.try_borrow_mut().ok().and_then(|mut v| {
            let (shown, row) = v.review_bound(idx)?;
            let key = row.rebind(&shown)?.key();
            v.menu_for(&app, &shown, key, photo_menu::Source::LibraryReviewTile, (px, py))
        });
        let open = at.is_some();
        *o.borrow_mut() = at;
        if open {
            s.record_open();
        }
        open
    });
    let (aw, r, o) = (app.as_weak(), roll.clone(), opened.clone());
    app.on_roll_tile_menu(move |x, y, px, py| {
        let Some(app) = aw.upgrade() else { return false };
        let at = r.try_borrow_mut().ok().and_then(|mut v| v.menu_open(&app, f64::from(x), f64::from(y), (px, py)));
        let open = at.is_some();
        *o.borrow_mut() = at;
        if open {
            serial.record_open();
        }
        open
    });
    let (aw, r) = (app.as_weak(), roll.clone());
    app.on_library_delete_key(move || {
        if let Some(app) = aw.upgrade() {
            delete_key(&app, &r);
        }
    });
    let (aw, r, n) = (app.as_weak(), roll.clone(), notices.clone());
    app.on_library_copy_key(move || {
        if let Some(app) = aw.upgrade() {
            copy_key(&app, &r, &n);
        }
    });
    let (aw, r, o) = (app.as_weak(), roll.clone(), opened.clone());
    app.on_roll_menu_stale(move || aw.upgrade().is_none_or(|app| stale(&app, &r, &o)));
    photo_menu::library(app, Rc::new(RollRows { roll: roll.clone(), opened, notices }));
}

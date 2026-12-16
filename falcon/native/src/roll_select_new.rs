//! "SELECT NEW / EDITED" OVER THE LIBRARY (the owner, 7 December 2026: "\"Select new / edited\" chooses those photos in
//! the Library"). The row of both menus over the Library (a roll tile's and a Review tile's) is always lit; a press
//! ([`RollView::select_new`]):
//!
//! - takes every folder the Library shows (its file scope, `RollView::file_scope`: every folder of the shown
//!   publication, not only those whose tiles were loaded) and reads, OFF the window's thread ([`judge`]), each folder's
//!   record of what Falcon exported into it as the Library reads it ([`crate::library_open::export_record`]: a folder or
//!   a record only in the cloud has none, and is never downloaded), then judges each photo of a folder with a record by
//!   the photo view's own rule (`support::export_verdict` over `support::shot_dest_names`: the photo's files' sizes and
//!   dates against the record; no photo file is opened). Folders without a record add nothing.
//! - draws nothing new while the records are read (the main session's decision, 7 December 2026); the window's timer
//!   takes the answer ([`RollView::select_new_landed`], in the roll's frame) and then, on the roll the press was made on:
//!   - no folder has a record: the photo view's words when the Library shows one folder (a folder with photos), else
//!     "Falcon didn't export these folders — nothing to compare against" (the main session's decision);
//!   - records, and no photo new or edited: the photo view's "Nothing new or edited in this folder";
//!   - else the new and edited photos of the shown list become the chosen photos, the earlier choice replaced as the
//!     photo view's row replaces its selection, with its words ("Selected 3 new + 2 edited (by size/date)") and, when
//!     three or more chosen photos were dropped, the Restore pill (`RollView::choose_these`).
//! - ends in exactly one of three ways, never without a word (the owner, 13 December 2026, "11A for now": "The answer
//!   acts at once when it comes. Its message shows as usual; while another card is on screen, the message goes only into
//!   the list of notifications, so that card stays and keeps acting on the photos it was about. If you changed the
//!   chosen photos after pressing, they stay as they are, and the message says the answer was not applied because you
//!   changed the selection; the same if you have left the Library or it shows another folder or arrangement. A dialog,
//!   or a photo that is opening, still holds the answer until it is done."; [`RollView::select_new_fate`]):
//!   - it WAITS, its words too, while a dialog is up or a photo is opening: from the moment the engine took a click's
//!     (or Enter's, or a row's) open (`roll_open::open_taken`) until it has landed, and while the window marks a photo
//!     as opening (`opening-photo`); each tick asks again; then it ends as below;
//!   - it is NOT APPLIED, the chosen photos stay as they are, and its words say why, when the Library was left after
//!     the press (as the window's timer saw it, even if shown again: `choice::surface_left` calls [`left`]), its roll
//!     ended, or it shows another cut (Folder, All photos, Days, Months, Years) or the other of Folder by folder
//!     and Merged: "Select new / edited was not applied:
//!     the Library shows other photos now."; else when the person changed the chosen photos after the press, by any
//!     change, also one that ends with the same photos chosen (`Choice::touched`; Falcon's own keeping of the choice in
//!     step with a newer listing is not the person's change): "Select new / edited was not applied: you changed the
//!     selection." (the main session's first words, 13 December 2026);
//!   - else it is APPLIED at once, as above.
//!
//!   A card on screen when it ends (a question card, a Restore card, a notice with or without a button, raised before
//!   or after the press) neither holds it nor is replaced: its words go into the bell's list only (`choice::note`), with
//!   no card and no Restore pill, and that card keeps acting on what it was about.
//!
//! It works in the Library's full view as well. A second press while the first is read replaces it.
use super::*;
use crate::{head_service::PhotoKey, identity::FolderIx, library_record::FolderRecord, roll_view::choice::Asker, support};
use std::collections::HashMap;
use std::cell::RefCell;
use std::sync::mpsc;

/// One folder the press reads: who it is, where, and the listing whose photos are judged.
type Folder = (FolderIx, Arc<PathBuf>, Arc<FolderRecord>);

/// What the reading found: how many folders hold a record, and each new or edited photo by who it is (`true`: edited).
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Judged {
    pub(crate) records: usize,
    pub(crate) photos: Vec<(FolderIx, String, bool)>,
}

/// A press whose answer is awaited: the roll it was made on, who asked, how many folders with photos the Library showed,
/// and the reader's answer; and what the person's later doings are measured against: the cut shown and the count of the
/// person's changes to the chosen photos at the press, and whether the Library was left since. `judged`: the answer,
/// once it has arrived, while it waits.
struct Pending {
    roll: usize,
    asker: Asker,
    folders: usize,
    answer: mpsc::Receiver<Judged>,
    /// The arrangement shown at the press: its cut, and Folder by folder or Merged (the same cut, another order).
    cut: Option<(crate::roll_model::Cut, crate::roll_model::MergeLayer)>,
    touched: Option<u64>,
    left: bool,
    judged: Option<Judged>,
}

/// What becomes of an arrived answer now ([`RollView::select_new_fate`]).
#[derive(Debug, PartialEq)]
enum Fate {
    /// It is applied: the photos chosen, or the words said.
    Use,
    /// It waits for a dialog or a photo's opening to end; asked again at the next tick.
    Wait,
    /// It is not applied, and these words say why.
    NotApplied(&'static str),
}

/// The words of an answer not applied because the Library was left or shows other photos (the main session's first
/// words, 13 December 2026).
pub(crate) const NOT_APPLIED_OTHER: &str = tr_noop!("Select new / edited was not applied: the Library shows other photos now.");
/// The words of an answer not applied because the person changed the selection after the press (the same).
pub(crate) const NOT_APPLIED_CHANGED: &str = tr_noop!("Select new / edited was not applied: you changed the selection.");

thread_local! {
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

/// The Library is left (`choice::surface_left`): an awaited answer will not be applied, also if the Library is shown
/// again before it arrives (leaving is the person's doing after the press); its words say so when it ends.
pub(crate) fn left() {
    PENDING.with(|p| if let Some(pending) = p.borrow_mut().as_mut() { pending.left = true; });
}

/// THE READING (off the window's thread): each folder's record, and each photo of a folder with one judged by the photo
/// view's rule. The order of `photos` is the folders' order and each listing's.
pub(crate) fn judge(folders: &[Folder]) -> Judged {
    let mut out = Judged::default();
    for (folder, path, record) in folders {
        let cloud_dir = falcon_decode::file_is_cloud_placeholder(path);
        let Some(manifest) = crate::library_open::export_record(path, cloud_dir) else { continue };
        out.records += 1;
        for row in 0..record.len() {
            let shot = record.shot(path, row);
            match support::export_verdict(&manifest, &support::shot_dest_names(&shot)) {
                support::ExportVerdict::New => out.photos.push((*folder, record.name(row).to_owned(), false)),
                support::ExportVerdict::Edited => out.photos.push((*folder, record.name(row).to_owned(), true)),
                support::ExportVerdict::Unchanged => {}
            }
        }
    }
    out
}

impl RollView {
    /// The press: the Library's file scope read on a worker; its answer lands in [`Self::select_new_landed`].
    pub(crate) fn select_new(&self, asker: Asker) {
        let Some(scope) = self.file_scope() else { return };
        let (snapshot, _) = scope.into_parts();
        let mut included: Vec<u32> = snapshot.included_folders.iter().copied().collect();
        included.sort_unstable();
        let folders: Vec<Folder> = included.iter().filter_map(|ix| snapshot.folders.get(ix))
            .map(|node| (node.record.folder, node.path.clone(), node.record.clone())).collect();
        let shown = folders.iter().filter(|(_, _, record)| record.len() > 0).count();
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("select-new-edited".into())
            .spawn(move || { let _ = tx.send(judge(&folders)); });
        if spawned.is_err() {
            crate::support::log_event("select-new-edited: the Library's reading could not start a worker — nothing chosen");
            return;
        }
        let cut = self.shown_snapshot().map(|s| (s.cut, s.merge_layer));
        let touched = self.choice().map(choice::Choice::touched);
        PENDING.with(|p| *p.borrow_mut() = Some(Pending {
            roll: self.cancelled, asker, folders: shown, answer: rx, cut, touched, left: false, judged: None,
        }));
    }

    /// What becomes of the arrived answer of `pending` now (the module's three ways): it waits while a dialog is up or a
    /// photo is opening; then it is not applied when the Library was left, its roll ended or it shows another cut or merge layer, or the
    /// person changed the chosen photos since the press; else it is applied. A card on screen changes none of this.
    fn select_new_fate(&self, app: &MainWindow, pending: &Pending) -> Fate {
        if app.get_modal_open() || app.get_opening_photo() || crate::roll_open::open_taken() {
            return Fate::Wait;
        }
        if pending.left || !app.get_library_mounted() || pending.roll != self.cancelled
            || self.shown_snapshot().map(|s| (s.cut, s.merge_layer)) != pending.cut
        {
            return Fate::NotApplied(NOT_APPLIED_OTHER);
        }
        if self.choice().map(choice::Choice::touched) != pending.touched {
            return Fate::NotApplied(NOT_APPLIED_CHANGED);
        }
        Fate::Use
    }

    /// The window's timer (the roll's frame): the press's answer, once it has arrived and [`Self::select_new_fate`] lets it,
    /// chooses and speaks, or says it was not applied; it waits as that says. Its words go on a card of their own, or, while
    /// another card is on screen, into the bell's list only.
    pub(super) fn select_new_landed(&mut self, app: &MainWindow) {
        let arrived = PENDING.with(|p| {
            let mut p = p.borrow_mut();
            let pending = p.as_mut()?;
            if pending.judged.is_none() {
                match pending.answer.try_recv() {
                    Ok(judged) => pending.judged = Some(judged),
                    Err(mpsc::TryRecvError::Empty) => return None,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        *p = None;
                        return None;
                    }
                }
            }
            Some(())
        });
        if arrived.is_none() { return; }
        let fate = PENDING.with(|p| p.borrow().as_ref().map(|pending| self.select_new_fate(app, pending)));
        // Another card on screen (whatever it is, raised before or after the press): the words go into the list only.
        let quiet = app.get_toast_show();
        let tell = |words: &str| if quiet { choice::note(app, words) } else { choice::say_for(app, words, 6_500) };
        match fate {
            Some(Fate::Use) => {}
            Some(Fate::NotApplied(why)) => {
                PENDING.with(|p| p.borrow_mut().take());
                tell(crate::i18n::tr(why));
                crate::support::log_event(&format!("select-new-edited: not applied: {why}"));
                return;
            }
            Some(Fate::Wait) | None => return,
        }
        let Some(pending) = PENDING.with(|p| p.borrow_mut().take()) else { return };
        let Some(judged) = pending.judged else { return };
        if judged.records == 0 {
            let words = if pending.folders > 1 {
                crate::i18n::tr("Falcon didn't export these folders — nothing to compare against")
            } else {
                crate::i18n::tr("Falcon didn't export this folder — nothing to compare against")
            };
            tell(words);
            return;
        }
        // The new and edited photos of the shown list, in its order, and their counts.
        let Some(shown) = self.shown_snapshot() else { return };
        let ixs: HashMap<FolderIx, u32> = shown.folders.iter().map(|(&ix, node)| (node.record.folder, ix)).collect();
        let mut keys: Vec<(usize, PhotoKey, bool)> = judged.photos.iter().filter_map(|(folder, name, edited)| {
            let ix = *ixs.get(folder)?;
            let key = PhotoKey { folder: ix, row: shown.folders[&ix].record.named_row(name)? };
            Some((*shown.order.ranks.get(&key)?, key, *edited))
        }).collect();
        keys.sort_unstable_by_key(|&(rank, ..)| rank);
        let edited = keys.iter().filter(|(.., e)| *e).count();
        let new = keys.len() - edited;
        if keys.is_empty() {
            // Do not clear the earlier choice: an answer of "none" is not a clear (the photo view's row).
            tell(&support::select_new_edited_toast(0, 0));
            crate::support::log_event("select-new-edited: nothing new or edited in the Library's folders");
            return;
        }
        let keys: Vec<PhotoKey> = keys.into_iter().map(|(_, key, _)| key).collect();
        if self.choose_these(app, pending.asker, &keys, &support::select_new_edited_toast(new, edited), quiet) {
            crate::support::log_event(&format!(
                "select-new-edited: {new} new + {edited} edited chosen in the Library ({} folder(s) with a record)", judged.records));
        }
    }
}

/// Whether a press's answer is awaited (the rows run the roll's frame until it is taken).
#[cfg(test)]
pub(crate) fn awaited() -> bool {
    PENDING.with(|p| p.borrow().is_some())
}

/// Whether a press's answer has arrived and waits (for a dialog or a photo's opening to end).
#[cfg(test)]
pub(crate) fn answer_waits() -> bool {
    PENDING.with(|p| p.borrow().as_ref().is_some_and(|x| x.judged.is_some()))
}

//! THE "SYNC RATINGS TO XMP" SWITCH: its one code path, and its one-time catch-up over one folder or several (the
//! owner, 7 December 2026: "if the user wants to sync, it syncs, what's all that graying out for"; "asking the question
//! is fine"). Nothing here draws.
//!
//! - **The press** ([`wire`]: `toggle-xmp-sync`, the ONE callback of the Review panel's switch in both views and of the
//!   Mac's menu bar row, `roll_menubar::menu_bar_command` while the Library is shown, `frame_control.rs`'s arm while the
//!   photo view is): on to off at once, in both views (sidecars already written stay). Off to on asks for the catch-up
//!   of the photos already rated, over:
//!   - **several folders** ([`Asker::Folders`]): every folder of the Library's file scope while the Library is shown
//!     (`RollView::file_scope`, not only the tiles loaded so far); in the photo view on a list opened from the Library,
//!     every folder of that list as the person can step through it (`library_open::list_folders`: the whole order the
//!     list was opened from, not only the part installed around the current photo), and within a folder only the
//!     photos in the list (the main session's decisions, 7 and 8 December 2026). The stars in memory are taken on the
//!     window's thread at the press ([`stars_in_memory`]: each open editing session's complete snapshot,
//!     `LibrarySaving::ratings_held`, and the photo view's own folder with its row's entries of photos outside its
//!     list), the other folders' saved review data is read OFF the window's thread ([`plan`],
//!     `review_peek::writable_peek`: a newer save still queued wins; a review file only in the cloud is never
//!     downloaded, its folder is left out) — never what a tile happens to draw. THE PRESS STAYS WITH THE VIEW WHERE IT
//!     WAS MADE (the owner, 13 December 2026, answer 6 A): it is never forgotten without a word, and each tick moves it
//!     on ([`step`], [`waited`]) until it ends in one of these ways. It ends silently once the switch is on by another
//!     way (the dialog agreed), and a new press replaces it and belongs to the view it is made in. In the view it was
//!     made in, it is counted again, as a new press, when what that view shows changed (the Library's publication is no
//!     longer current: another listing or another folder; the same opening of the list in another order or with a
//!     member's new listing; a folder whose review data could not be read reads now) or any mark changed since the
//!     count (as Apply rotations counts again when its list changed, `library_rotations::answered`); it WAITS while the
//!     Library's walk is not finished, a folder still lists or waits for its review data, or another dialog is up; then
//!     ([`question`]) nothing rated: the switch goes on with no question and the catch-up writes nothing; else kind 7
//!     with the count of rated photos, its title naming the folders that hold them when two or more do
//!     (`confirm_dialog::State::tell_folders_sidecars`). If the person is NOT in that view at the moment Falcon would
//!     ask (the folders found, the count done, no dialog up; the main session's reading, 13 December 2026), a card says
//!     that sync was not turned on ([`left`]: an informational notice, the bell's list and the short notice on screen,
//!     as the Library's "Those photos are no longer in this folder"), and the press ends: nothing asked, nothing
//!     written, the switch off, also when nothing is rated. Not in that view: for a press over the Library, the Library
//!     is not shown; for a press in the photo view on a list from the Library, the Library is shown, or the photo view
//!     shows another opening of a list or a folder opened as a folder. So a person who leaves and is back by then is
//!     asked. A press over the Library whose folders are not all found waits for them while the person is away too,
//!     counted again on the Library's newest listing. A press over the Library while its shown listing is not its
//!     newest is counted on the tick once it is. The owner's answer of 13 December 2026 for two cases ("2(a)B", and of
//!     (b) "or just B"): a press that still waits for folders to be found or listed (the Library's newest listing, its
//!     walk, a folder still listing) ten seconds after the person's press, in the view it was made in with no other
//!     dialog up, gets one informational card that Falcon is still finding folders and will ask once they are found,
//!     and keeps waiting ([`finding`]: once a press, a count Falcon starts again by itself being the same press; not
//!     for a wait for the count, for a folder's review data or for another dialog alone). A folder whose saved review
//!     data is there but cannot be read now (`writable_peek` refuses it) is left out of the count and counted
//!     ([`Plan::unreadable`]): the question's body ends with a sentence saying how many, or, with nothing rated in the
//!     folders that could be read, a card says it beside turning sync on ([`unreadable_words`]); nothing is said with
//!     the "you left the view" card. The ten seconds and the words are the main session's first ideas.
//!   - **the open folder** (the photo view on one folder opened as a folder, or on a list from the Library that is
//!     installed whole and holds every photo of its one folder): asked at once; its count is the window's
//!     `count-rated`, its catch-up on the agreement `support::xmp_backfill` over its list and its record. Nothing rated:
//!     the switch goes on and nothing is written, an XMP file holding an old star keeps it (the owner, 13 December
//!     2026, answer 7 B: "When nothing in what you are looking at is rated, nothing is written"); its record is
//!     reseeded with its stars now (`support::reseed_xmp_journal`), so the normal save writes a star given from then
//!     on.
//! - **The agreement** (`xmp-backfill-confirm`, kind 7's "Write sidecars") over several folders ([`run`]): the
//!   catch-up writes only in the folders the question counted, those holding a rated photo; each is one message on the
//!   writer's FIFO ([`FolderWrites`], `support::enqueue_xmp_catch_up`), done on the writer thread (inline on this
//!   thread only when no writer is up) with the stars held in memory at the agreement ([`stars_in_memory`] again),
//!   else the folder's saved review data read on the writer when it takes the folder: each rated photo's sidecars get
//!   its stars. The writer skips unrated photos and files already gone when it checks them. For a rated photo an
//!   existing sidecar only in the cloud is read and written as any other. At the agreement, on this thread, each planned folder's own record of what was synced
//!   (`FolderRow::xmp_journal`, keyed by name, one folder's names; only a folder the photo view has a row for has one)
//!   is reseeded with that folder's stars alone, also a folder with nothing rated that gets no message, and the switch
//!   goes on once the messages are queued, without waiting for the writer; from then on the normal save writes what it still has waiting,
//!   in any folder, as with the switch on. A sidecar is written beside a photo, never into it, and the photo file is
//!   never opened (`falcon_decode::write_xmp_rating_sidecar`), so a photo only in the cloud stays there. Cancel (the
//!   button, Escape, Enter) leaves the switch off and writes nothing.
//! - **The photo view's wait**: in the photo view the switch and the agreement wait while a folder opens
//!   (`opening-photo`); while the Library is shown they never wait for the photo view opening a folder behind it.
//! - **The Mac's row** ([`row_acts`]): while the Library is shown, lit whenever no dialog is up, whether or not the
//!   photo view has a photo or is opening one; dark while a field is typed in, as every row of the bar that acts on
//!   photos (`roll_menubar::menu_bar_target`).
use crate::*;
use crate::roll_model::Node;
use std::sync::mpsc;

/// One photo of a folder's catch-up: its name (the folder's record is keyed by it), its stars when counted and its
/// present files, each with whether it is the RAW (its sidecar `name.xmp`; the finished file's `name.ext.xmp`).
struct Photo {
    name: String,
    stars: u8,
    files: Vec<(PathBuf, bool)>,
}

/// One folder's catch-up: every photo of it the count covers.
pub(crate) struct Folder {
    pub(crate) folder: identity::FolderIx,
    dir: PathBuf,
    photos: Vec<Photo>,
}

impl Folder {
    /// Its rated photos (one star or more).
    pub(crate) fn rated(&self) -> usize {
        self.photos.iter().filter(|p| p.stars >= 1).count()
    }
}

/// What one press counted, off the window's thread.
pub(crate) struct Plan {
    pub(crate) folders: Vec<Folder>,
    /// Folders are still being found: the Library's walk is not finished, or a folder still lists. No question yet,
    /// and after ten seconds of it the card "Still finding folders" ([`finding`]).
    pub(crate) finding: bool,
    /// The folders it waits for because their review data was unreadable when last opened
    /// (`support::review_data_unresolved`): no question yet, and once one reads, the press is counted again.
    unresolved: Vec<PathBuf>,
    /// The folders left out because their saved review data is there but could not be read now
    /// (`review_peek::writable_peek` refused it: only in the cloud, damaged, a read refused): the question, or the card
    /// beside turning sync on, says how many ([`unreadable_words`]).
    pub(crate) unreadable: usize,
}

impl Plan {
    /// No question yet: folders are still being found, or a folder waits for its review data.
    pub(crate) fn waits(&self) -> bool {
        self.finding || !self.unresolved.is_empty()
    }
    pub(crate) fn rated(&self) -> usize {
        self.folders.iter().map(Folder::rated).sum()
    }
    /// The folders holding rated photos (the title names them when two or more; the agreement writes to these alone).
    pub(crate) fn rated_folders(&self) -> usize {
        self.folders.iter().filter(|f| f.rated() > 0).count()
    }
}

/// One folder a press counts: its node, and the rows of it the count covers (`None`: every photo of its listing, the
/// Library's; `Some`: the photos of the photo view's list in it).
pub(crate) struct Scope {
    pub(crate) node: Node,
    pub(crate) rows: Option<Vec<u32>>,
}

/// The view a press was made in: a person not in it when Falcon would ask is told with a card; what it shows changed
/// meanwhile: counted again.
enum Seen {
    /// The Library: its file scope's publication (another listing or another folder: no longer current).
    Library(roll_model::SelectionPublication),
    /// The Library before a listing of it is shown (just entered, or between two listings): there is nothing to count
    /// yet, and the press waits for the listing ([`Phase::Newest`]).
    Unlisted,
    /// The photo view's list from the Library (`library_open::ListFolders::stamp`: its first part is the opening, so
    /// another opening is another list; the rest changes with the same list's order or a member's new listing).
    List((u64, u64, usize)),
}

/// A press over several folders that has not ended: the view it was made in, the marks' generation when it was last
/// counted (a mark since: counted again), where it stands, and the person's press it came from.
struct Pending {
    seen: Seen,
    marks: u64,
    phase: Phase,
    press: Press,
}

/// The person's press a waiting press comes from: when it was made, and whether the card "Still finding folders" was
/// said for it. A count Falcon starts again by itself keeps it (the same press: the ten seconds are not started again
/// and the card is not said again); a new press by the person is a new one.
#[derive(Clone, Copy)]
struct Press {
    at: std::time::Instant,
    said: bool,
}

impl Press {
    fn now() -> Self {
        Press { at: std::time::Instant::now(), said: false }
    }
}

/// How long a press waits for folders to be found before the card "Still finding folders" says so (the main session's
/// first idea, 13 December 2026, for the owner's answer 2(a) B).
const FINDING_AFTER: std::time::Duration = std::time::Duration::from_secs(10);

enum Phase {
    /// Over the Library, whose shown listing is not its newest, or which shows no listing yet ([`Seen::Unlisted`]):
    /// counted on the tick once its newest is shown (as Apply rotations waits for it, `library_rotations::step`).
    Newest,
    /// The count on its way.
    Counting(mpsc::Receiver<Plan>),
    /// Counted: waits for the folders to be found and for no other dialog to be up.
    Counted(Plan),
}

/// Whose photos a press of the switch asks about.
enum Asker {
    /// The photo view on one folder: the catch-up as it always was.
    Folder,
    /// Several folders: the Library's file scope, or the folders of the photo view's list.
    Folders { scopes: Vec<Scope>, walk_finished: bool, seen: Seen },
    /// Nothing listed yet: nothing to count.
    Nothing,
}

/// The press over several folders that has not ended yet, and the counted plan the open question is about.
#[derive(Default)]
pub(crate) struct State {
    pending: RefCell<Option<Pending>>,
    asked: RefCell<Option<Plan>>,
}

#[cfg(test)]
impl State {
    /// A count on its way, or a press waiting for the Library's newest listing (the rows wait for it to be taken in).
    pub(crate) fn counting(&self) -> bool {
        self.pending.borrow().as_ref().is_some_and(|p| !matches!(p.phase, Phase::Counted(_)))
    }
    /// A press that has not ended: counting, or counted and waiting to ask.
    pub(crate) fn waiting(&self) -> bool {
        self.pending.borrow().is_some()
    }
    /// The rows' clock: the waiting press made `by` earlier than it was (no row sleeps ten seconds).
    pub(crate) fn backdate(&self, by: std::time::Duration) {
        if let Some(p) = self.pending.borrow_mut().as_mut() {
            p.press.at = p.press.at.checked_sub(by).expect("the clock reaches back that far");
        }
    }
}

/// THE WINDOW'S PIECES THE SWITCH READS AND WRITES: the dialog's state, the Library's roll, the photo view's list,
/// store and folder table (each folder's record of what was synced is its row's), and the notices' intake (the bell's
/// list and the short notice on screen, `operation_notices::State::pending`).
pub(crate) struct Parts {
    pub(crate) state: State,
    pub(crate) confirm: Rc<confirm_dialog::State>,
    pub(crate) roll: Rc<RefCell<roll_view::RollView>>,
    pub(crate) shots: Arc<Mutex<identity::LiveList>>,
    pub(crate) review: Rc<review_store::ReviewStore>,
    pub(crate) folders: Rc<folder_table::FolderTable>,
    pub(crate) notices: Rc<RefCell<Vec<crate::tick::NotifEntry>>>,
}

thread_local! {
    /// The pieces [`wire`] wired last on this thread (one window a thread), for the tick's [`frame`].
    static WIRED: RefCell<std::rc::Weak<Parts>> = const { RefCell::new(std::rc::Weak::new()) };
}

#[cfg(test)]
thread_local! {
    /// A test rig's writer channel, drained by the writer's own loop (`support::writer_loop`) on a thread of the rig's:
    /// the agreement's messages go there in place of the app's writer.
    pub(crate) static TEST_WRITER: RefCell<Option<mpsc::Sender<support::WriteMsg>>> = const { RefCell::new(None) };
}

/// The switch's two callbacks (once, where the window is wired; a test rig wires its own pieces the same way).
pub(crate) fn wire(app: &MainWindow, parts: Parts) -> Rc<Parts> {
    let parts = Rc::new(parts);
    WIRED.with(|w| *w.borrow_mut() = Rc::downgrade(&parts));
    // `toggle-xmp-sync` does not flip `xmp-sync` itself: Rust owns the flip (a cancelled catch-up leaves it off).
    let (awz, photo_gate, p) = (app.as_weak(), app.as_weak(), parts.clone());
    app.on_toggle_xmp_sync(move || {
        // The photo view's wait for a folder still opening; over the Library the switch never waits for it.
        if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo() && !a.get_library_mounted()) { return; }
        let Some(a) = awz.upgrade() else { return };
        if a.get_xmp_sync() {
            // currently ON → turn OFF. Existing sidecars are left on disk untouched.
            a.set_xmp_sync(false);
            log_event("xmp-sync: OFF (existing sidecars left untouched)");
            return;
        }
        press(&a, &p);
    });
    let (awz, photo_gate, p) = (app.as_weak(), app.as_weak(), parts.clone());
    app.on_xmp_backfill_confirm(move || {
        if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo() && !a.get_library_mounted()) { return; }
        let Some(a) = awz.upgrade() else { return };
        let asked = p.state.asked.borrow_mut().take();
        match asked {
            Some(plan) => run(&a, &p, plan),
            // The photo view's own question over its one folder, never while that folder's list is being installed.
            None if !a.get_opening_photo() => folder_confirmed(&a, &p),
            None => {}
        }
        a.set_confirm_kind(0);
    });
    parts
}

/// The frame pipeline's step: a press that has not ended moves on (counted, asked, or told with a card).
pub(crate) fn frame(app: &MainWindow) {
    if let Some(parts) = WIRED.with(|w| w.borrow().upgrade()) {
        step(app, &parts);
    }
}

/// One tick of [`frame`] on these pieces: the press waiting for the Library's newest listing is counted once it is
/// shown (until then folders are still being found: [`finding`] in the view the press was made in); a count that has
/// arrived, or a counted press still waiting, goes to [`waited`]. A press ends silently once the switch is on by
/// another way (the dialog agreed).
pub(crate) fn step(app: &MainWindow, parts: &Parts) {
    let Some(mut pending) = parts.state.pending.borrow_mut().take() else { return };
    if app.get_xmp_sync() {
        return;
    }
    let plan = match pending.phase {
        Phase::Newest => {
            match library_asker(parts) {
                Asker::Folders { scopes, walk_finished, seen: Seen::Library(publication) } if publication.is_current() => {
                    count(app, parts, scopes, walk_finished, Seen::Library(publication), pending.press);
                }
                Asker::Nothing if !here(app, &pending.seen) => left(app, parts, pending),
                _ => {
                    if here(app, &pending.seen) {
                        finding(app, parts, &mut pending.press);
                    }
                    *parts.state.pending.borrow_mut() = Some(pending);
                }
            }
            return;
        }
        Phase::Counting(rx) => match rx.try_recv() {
            Ok(plan) => plan,
            Err(mpsc::TryRecvError::Empty) => {
                pending.phase = Phase::Counting(rx);
                *parts.state.pending.borrow_mut() = Some(pending);
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                log_event("xmp-sync: the catch-up's count ended without an answer — nothing asked");
                return;
            }
        },
        Phase::Counted(plan) => plan,
    };
    waited(app, parts, pending.seen, pending.marks, pending.press, plan);
}

/// Whether the person is in the view the press was made in: the Library shown, for a press over it; for a press in
/// the photo view on a list from the Library, the photo view shown on that same opening of the list.
fn here(app: &MainWindow, seen: &Seen) -> bool {
    match seen {
        Seen::Library(_) | Seen::Unlisted => app.get_library_mounted(),
        Seen::List(stamp) => !app.get_library_mounted() && library_open::list_folders().is_some_and(|list| list.stamp.0 == stamp.0),
    }
}

/// A COUNTED PRESS, each tick until it ends (the owner, 13 December 2026, answer 6 A: "The press stays with the view
/// where you made it"). In that view: counted again when what it shows changed (the Library's publication is no
/// longer current, the list's order or listing changed, a folder whose review data could not be read now reads) or a
/// mark changed since the count; it waits while the folders are not all found or another dialog is up; then the
/// question ([`question`]). Not in that view at the moment Falcon would ask (the folders found, no dialog up): a card
/// says sync was not turned on, and the press ends with nothing asked or written, the switch off, also when nothing is
/// rated. A press over the Library whose folders are not all found waits for them while the person is away too,
/// counted again on the Library's newest listing, so the card comes when Falcon would have asked; a person back in
/// the Library by then is asked (the main session's reading, 13 December 2026). While it waits in that view for
/// folders to be found: [`finding`].
fn waited(app: &MainWindow, parts: &Parts, seen: Seen, marks_then: u64, mut press: Press, plan: Plan) {
    let stale = matches!(&seen, Seen::Library(publication) if !publication.is_current())
        || plan.unresolved.iter().any(|dir| !support::review_data_unresolved(dir));
    if here(app, &seen) {
        let list_changed = matches!(&seen, Seen::List(stamp) if library_open::list_folders().is_none_or(|list| list.stamp != *stamp));
        if stale || list_changed || marks() != marks_then {
            log_event("xmp-sync: the view or a mark changed since the catch-up's count — counting again");
            again(app, parts, press);
            return;
        }
        if plan.waits() || app.get_modal_open() {
            if plan.finding {
                finding(app, parts, &mut press);
            }
            *parts.state.pending.borrow_mut() = Some(Pending { seen, marks: marks_then, phase: Phase::Counted(plan), press });
            return;
        }
        question(app, parts, plan);
        return;
    }
    let waits_for_library = plan.waits() && matches!(seen, Seen::Library(_));
    let pending = Pending { seen, marks: marks_then, phase: Phase::Counted(plan), press };
    if !waits_for_library {
        left(app, parts, pending);
    } else if !stale {
        *parts.state.pending.borrow_mut() = Some(pending);
    } else {
        match library_asker(parts) {
            Asker::Folders { scopes, walk_finished, seen } => start(app, parts, scopes, walk_finished, seen, press),
            _ => left(app, parts, pending),
        }
    }
}

/// THE PRESS STILL WAITS FOR FOLDERS TO BE FOUND, in the view it was made in (the owner, 13 December 2026, answer
/// 2(a) B; the main session's first ideas for the time and the words): once ten seconds have passed since the person's
/// press ([`FINDING_AFTER`], plain time from the press) and no other dialog is up, an informational card says Falcon
/// is still finding folders and will ask once they are found, once for the press; the press keeps waiting. Not for a
/// press that waits only for its count, for a folder's review data or for another dialog to close.
fn finding(app: &MainWindow, parts: &Parts, press: &mut Press) {
    if press.said || app.get_modal_open() || press.at.elapsed() < FINDING_AFTER {
        return;
    }
    press.said = true;
    let words = i18n::tr("Still finding folders. Falcon will ask about Sync ratings to XMP once they are found.");
    parts.notices.borrow_mut().push(crate::tick::NotifEntry::info(words, std::time::Instant::now()));
    log_event("xmp-sync: the catch-up still waits for folders to be found — said");
}

/// The sentence for folders left out of the count because their saved review data could not be read (the owner, 13
/// December 2026, answer 2(b) B; the main session's first wording): `None` when there are none.
pub(crate) fn unreadable_words(folders: usize) -> Option<String> {
    (folders > 0).then(|| tr_plural!(folders,
        "{n} folder's ratings could not be read and was not counted.",
        "{n} folders' ratings could not be read and were not counted."))
}

/// The person left the view the press was made in: once no other dialog is up, the card, and the press ends; until
/// then it waits.
fn left(app: &MainWindow, parts: &Parts, pending: Pending) {
    if app.get_modal_open() {
        *parts.state.pending.borrow_mut() = Some(pending);
        return;
    }
    let words = i18n::tr("Sync ratings to XMP was not turned on: you left the view where you turned it on.");
    parts.notices.borrow_mut().push(crate::tick::NotifEntry::info(words, std::time::Instant::now()));
    log_event("xmp-sync: the view the switch was pressed in was left before the catch-up could ask — not turned on, said");
}

/// Whether a press of the Mac's row acts while the Library is shown (its bit, `roll_menubar::menu_bar_target`, and
/// its arm there, `menu_bar_command`): whenever no dialog is up.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn row_acts(app: &MainWindow) -> bool {
    !app.get_modal_open()
}

/// Off to on, the person's press: the catch-up over whose photos the press asks about (a press that has not ended is
/// replaced, and the new one belongs to the view it is made in).
fn press(app: &MainWindow, parts: &Parts) {
    again(app, parts, Press::now());
}

/// The press `press` counted (again, when Falcon counts it again by itself: the same press).
fn again(app: &MainWindow, parts: &Parts, press: Press) {
    parts.state.pending.borrow_mut().take();
    match asker(app, parts) {
        Asker::Folder => folder_on(app, parts),
        Asker::Folders { scopes, walk_finished, seen } => start(app, parts, scopes, walk_finished, seen, press),
        // Over the Library with no listing shown yet: the press waits for it and is counted then, never forgotten
        // without a word (in that view the card "Still finding folders" after ten seconds; left: the card for that).
        Asker::Nothing if app.get_library_mounted() => {
            *parts.state.pending.borrow_mut() = Some(Pending { seen: Seen::Unlisted, marks: marks(), phase: Phase::Newest, press });
        }
        Asker::Nothing => {}
    }
}

/// A press over several folders: counted now, or, over the Library while its shown listing is not its newest, on the
/// tick once it is.
fn start(app: &MainWindow, parts: &Parts, scopes: Vec<Scope>, walk_finished: bool, seen: Seen, press: Press) {
    if matches!(&seen, Seen::Library(publication) if !publication.is_current()) {
        *parts.state.pending.borrow_mut() = Some(Pending { seen, marks: marks(), phase: Phase::Newest, press });
        return;
    }
    count(app, parts, scopes, walk_finished, seen, press);
}

/// Whose photos the press asks about: over the Library, its file scope; in the photo view, the folders of its list
/// from the Library as the person can step through it, unless that list is installed whole and holds every photo of
/// its one folder; a folder opened as a folder, its one folder.
fn asker(app: &MainWindow, parts: &Parts) -> Asker {
    if app.get_library_mounted() {
        return library_asker(parts);
    }
    if !library_open::library_installed() {
        return Asker::Folder;
    }
    let Some(list) = library_open::list_folders() else { return Asker::Nothing };
    let installed = parts.shots.lock().unwrap_or_else(|e| e.into_inner()).snapshot().0.len();
    if let [(node, rows)] = list.folders.as_slice() {
        if rows.len() == installed && rows.len() == node.record.len() {
            return Asker::Folder;
        }
    }
    let scopes = list.folders.into_iter().map(|(node, rows)| Scope { node, rows: Some(rows) }).collect();
    Asker::Folders { scopes, walk_finished: true, seen: Seen::List(list.stamp) }
}

/// The Library's file scope (every folder of it, not only the tiles loaded so far), whether or not the Library is
/// shown now (a press over it that waits for its folders is counted again on its newest listing while the person is
/// away).
fn library_asker(parts: &Parts) -> Asker {
    let Some(scope) = parts.roll.try_borrow().ok().and_then(|view| view.file_scope()) else { return Asker::Nothing };
    let (snapshot, publication) = scope.into_parts();
    let mut included: Vec<u32> = snapshot.included_folders.iter().copied().collect();
    included.sort_unstable();
    let scopes = included.iter().filter_map(|ix| snapshot.folders.get(ix).cloned())
        .map(|node| Scope { node, rows: None }).collect();
    Asker::Folders { scopes, walk_finished: snapshot.progress == roll_model::Progress::Finished, seen: Seen::Library(publication) }
}

/// The photo view on one folder, off to on: the count of its own list; nothing rated: the switch goes on and nothing
/// is written; else kind 7 over the window's `count-rated`.
fn folder_on(a: &MainWindow, parts: &Parts) {
    // currently OFF → turning ON. Count photos already rated (>=1) in the live folder.
    let snap = parts.shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let ratings = parts.review.ratings();
    let rated = ratings.iter().take(snap.len()).filter(|&&r| r >= 1).count();
    if rated == 0 {
        // Nothing rated: nothing is written, in the photo view too (the owner, 13 December 2026, answer 7 B: "When
        // nothing in what you are looking at is rated, nothing is written"); an XMP file holding an old star keeps it.
        // The folder's record of what was synced is brought in line with its stars now, so the normal save writes a
        // star given or changed from here on and nothing for a photo whose star did not change.
        support::reseed_xmp_journal(&snap, &ratings, &parts.folders.row().xmp_journal);
        a.set_xmp_sync(true);
        log_event("xmp-sync: ON (no rated photos; nothing written, the folder's record of what was synced reseeded)");
    } else {
        // open the two-button catch-up confirm; the confirm callback does the write + enables.
        parts.state.asked.borrow_mut().take();
        parts.confirm.tell_folder_sidecars();
        confirm_dialog::ask(a, &parts.confirm, confirm_dialog::ConfirmKind::WriteSidecars);
    }
}

/// In the one-folder photo view, "Write sidecars" queues only rated photos and resets
/// the folder's record of all ratings before enabling normal saves.
fn folder_confirmed(a: &MainWindow, parts: &Parts) {
    let snap = parts.shots.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let (files, photos) = support::xmp_backfill(&snap, &parts.review.ratings(), &parts.folders.row().xmp_journal);
    a.set_xmp_sync(true);
    log_event(&format!(
        "xmp-sync: ON — backfill queued {files} sidecar-write(s) for {photos} rated photo(s)"
    ));
}

/// The marks' generation now (`LibrarySaving::generation`; 0 with no manager).
fn marks() -> u64 {
    library_persistence::sessions().and_then(|s| s.try_borrow().ok().map(|s| s.generation())).unwrap_or(0)
}

/// THE STARS IN MEMORY NOW for these folders, by name, each folder's map complete (a name it does not hold is unrated):
/// the photo view's own folder (its list's photos with the store's values, and its row's entries of photos outside the
/// list), and over it each open editing session's complete snapshot (`LibrarySaving::ratings_held`), newer. Not the
/// photo view's while a folder opens there (its store is being installed) or while its list spans several folders
/// (their stars go through the editing sessions).
fn stars_in_memory(app: &MainWindow, parts: &Parts, folders: &[identity::FolderIx]) -> HashMap<identity::FolderIx, HashMap<String, u8>> {
    let mut held = HashMap::new();
    if !app.get_opening_photo() && !library_open::marks_through_library() {
        let (shots, index) = parts.shots.lock().unwrap_or_else(|e| e.into_inner()).snapshot();
        let mut owners: Vec<identity::FolderIx> = Vec::new();
        match index.folders() {
            identity::ListFolders::One(folder) => owners.push(folder),
            identity::ListFolders::Each(each) => for folder in each {
                if !owners.contains(folder) { owners.push(*folder); }
            },
        }
        for owner in owners.into_iter().filter(|o| folders.contains(o)) {
            let mut map = parts.review.marked_of(owner, &shots);
            if let Some(row) = parts.folders.row_of(owner) {
                support::merge_selection_extra(&mut map, &row.leftovers.borrow());
            }
            held.insert(owner, map.into_iter().map(|(name, sel)| (name, sel.rating.min(5))).collect());
        }
    }
    if let Some(saving) = library_persistence::sessions() {
        let saving = saving.borrow();
        for &folder in folders {
            if let Some(stars) = saving.ratings_held(folder) {
                held.insert(folder, stars);
            }
        }
    }
    held
}

/// Starts the count over several folders: the stars held in memory now are taken here, on the window's thread; the
/// saved review data of every other folder is read on a worker ([`plan`]).
fn count(app: &MainWindow, parts: &Parts, scopes: Vec<Scope>, walk_finished: bool, seen: Seen, press: Press) {
    let folders: Vec<identity::FolderIx> = scopes.iter().map(|s| s.node.record.folder).collect();
    let held = stars_in_memory(app, parts, &folders);
    let marks = marks();
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("xmp-catch-up-count".into())
        .spawn(move || { let _ = tx.send(plan(&scopes, walk_finished, held)); });
    if spawned.is_ok() {
        *parts.state.pending.borrow_mut() = Some(Pending { seen, marks, phase: Phase::Counting(rx), press });
    } else {
        log_event("xmp-sync: the catch-up's count could not start a worker — nothing asked");
    }
}

/// THE COUNT (off the window's thread): each folder's photos with their stars, from `held` (the stars in memory) or
/// its saved review data. A folder still listing marks the plan as still finding folders, one waiting for its review
/// data as waiting for it; a folder not listed (in the cloud, refused) is left out, and so is one whose saved review
/// data is there but cannot be read now, which is counted in [`Plan::unreadable`] (a folder with no saved review data
/// has nothing rated).
pub(crate) fn plan(scopes: &[Scope], walk_finished: bool, mut held: HashMap<identity::FolderIx, HashMap<String, u8>>) -> Plan {
    use crate::library_record::FolderState;
    let mut out = Plan { folders: Vec::new(), finding: !walk_finished, unresolved: Vec::new(), unreadable: 0 };
    for Scope { node, rows } in scopes {
        let unresolved = support::review_data_unresolved(&node.path);
        let listing = node.record.state == FolderState::InProgress;
        out.finding |= listing;
        if unresolved {
            out.unresolved.push(node.path.as_ref().clone());
        }
        if unresolved || listing {
            continue;
        }
        if node.record.state != FolderState::Complete {
            continue;
        }
        let stars: HashMap<String, u8> = match held.remove(&node.record.folder) {
            Some(stars) => stars,
            None => match review_peek::writable_peek(&node.path) {
                Ok(review_peek::ReviewPeek::Known { snapshot, .. }) => {
                    snapshot.photos.into_iter().map(|(name, sel)| (name, sel.rating.min(5))).collect()
                }
                Ok(_) => HashMap::new(),
                Err(_) => {
                    out.unreadable += 1;
                    continue;
                }
            },
        };
        let len = node.record.len();
        let rows: Vec<usize> = match rows {
            Some(rows) => rows.iter().map(|&r| r as usize).filter(|&r| r < len).collect(),
            None => (0..len).collect(),
        };
        let photos = rows.into_iter().map(|row| {
            let shot = node.record.shot(&node.path, row);
            let files = [shot.raw.map(|p| (p, true)), shot.jpg.map(|p| (p, false))].into_iter().flatten().collect();
            Photo { stars: stars.get(&shot.name).copied().unwrap_or(0), files, name: shot.name }
        }).collect();
        out.folders.push(Folder { folder: node.record.folder, dir: node.path.as_ref().clone(), photos });
    }
    out
}

/// The counted plan, in the view the press was made in, its folders found and no other dialog up ([`waited`]):
/// nothing rated: on, with no question and nothing written, and a card says how many folders could not be read when
/// any could not; else kind 7 with the rated photos, the folders holding them and the folders that could not be read
/// (its body says how many, [`unreadable_words`]).
fn question(app: &MainWindow, parts: &Parts, plan: Plan) {
    let rated = plan.rated();
    if rated == 0 {
        let unreadable = unreadable_words(plan.unreadable);
        run(app, parts, plan);
        if let Some(words) = unreadable {
            parts.notices.borrow_mut().push(crate::tick::NotifEntry::info(words, std::time::Instant::now()));
            log_event("xmp-sync: ON with nothing rated; folders whose review data could not be read were not counted — said");
        }
        return;
    }
    let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    parts.confirm.tell_folders_sidecars(count(rated), count(plan.rated_folders()), unreadable_words(plan.unreadable).unwrap_or_default());
    *parts.state.asked.borrow_mut() = Some(plan);
    confirm_dialog::ask(app, &parts.confirm, confirm_dialog::ConfirmKind::WriteSidecars);
}

/// THE CATCH-UP OVER SEVERAL FOLDERS, then the switch on: the folders holding a rated photo (those the question
/// counted) each go to the writer's FIFO from this thread, with the stars held in memory now (none for a folder: the
/// writer reads its saved review data when it takes it); a star given after this is written by the normal
/// save, and for a folder with no stars held now the writer's later read can already include it; the catch-up
/// writes to no other folder; each planned folder's own record is reseeded here with its own photos alone (the
/// stars held now, else as counted), also one that gets no message.
fn run(app: &MainWindow, parts: &Parts, plan: Plan) {
    let ids: Vec<identity::FolderIx> = plan.folders.iter().map(|f| f.folder).collect();
    let mut now = stars_in_memory(app, parts, &ids);
    let (mut written, mut photos) = (0usize, 0usize);
    for folder in plan.folders {
        let stars = now.remove(&folder.folder);
        reseed(&parts.folders, &folder, stars.as_ref());
        if folder.rated() == 0 {
            continue;
        }
        written += 1;
        photos += folder.photos.len();
        send(FolderWrites {
            dir: folder.dir,
            photos: folder.photos.into_iter().map(|p| (p.name, p.files)).collect(),
            stars,
        });
    }
    app.set_xmp_sync(true);
    log_event(&format!("xmp-sync: ON — catch-up queued over {written} folder(s) holding rated photos ({photos} photo(s) checked)"));
}

/// One folder's writes to the app's writer (a test rig's own channel when it set one, [`TEST_WRITER`]).
fn send(writes: FolderWrites) {
    #[cfg(test)]
    let writes = match TEST_WRITER.with(|w| w.borrow().clone()) {
        Some(tx) => return support::enqueue_xmp_catch_up_via(Some(&tx), writes),
        None => writes,
    };
    support::enqueue_xmp_catch_up(writes);
}

/// A folder's own record of what was synced (the photo view's row of it, when it has one), reseeded with that folder's
/// stars alone (`stars`: as held in memory now, else as counted): no other folder's record is touched, so a name
/// repeated in another folder never reaches it.
pub(crate) fn reseed(folders: &folder_table::FolderTable, folder: &Folder, stars: Option<&HashMap<String, u8>>) {
    if let Some(row) = folders.row_of(folder.folder) {
        let mut journal = row.xmp_journal.borrow_mut();
        journal.clear();
        journal.extend(folder.photos.iter().map(|p| {
            (p.name.clone(), stars.map_or(p.stars, |now| now.get(&p.name).copied().unwrap_or(0)))
        }));
    }
}

/// ONE FOLDER'S CATCH-UP AS THE WRITER DOES IT (`WriteMsg::XmpCatchUp`, on the writer thread; inline only with no
/// writer up): each photo's stars from what was held in memory at the agreement (`stars`), else from the folder's saved
/// review data read here when the writer takes the folder (a newer save still queued wins; review data that cannot be
/// read: the folder is left as it is).
pub(crate) struct FolderWrites {
    pub(crate) dir: PathBuf,
    photos: Vec<(String, Vec<(PathBuf, bool)>)>,
    stars: Option<HashMap<String, u8>>,
}

impl FolderWrites {
    /// Skip unrated photos before checking any files. For each rated photo, check only file attributes
    /// so an online-only photo stays in the cloud. Pass each present file's sidecar to `sink` and its
    /// result to `done`.
    pub(crate) fn write(self, sink: &mut dyn FnMut(&Path, u8) -> std::io::Result<()>, done: &mut dyn FnMut(&Path, std::io::Result<()>)) {
        let stars = match self.stars {
            Some(stars) => stars,
            None => match review_peek::writable_peek(&self.dir) {
                Ok(review_peek::ReviewPeek::Known { snapshot, .. }) => {
                    snapshot.photos.into_iter().map(|(name, sel)| (name, sel.rating.min(5))).collect()
                }
                Ok(_) => HashMap::new(),
                Err(_) => {
                    log_event("xmp-sync: a folder's review data could not be read at the catch-up — left as it is");
                    return;
                }
            },
        };
        for (name, files) in self.photos {
            let n = stars.get(&name).copied().unwrap_or(0);
            if n == 0 {
                continue;
            }
            for (file, raw) in files {
                if !std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file()) {
                    continue;
                }
                let sidecar = falcon_decode::sidecar_path_for(&file, raw);
                let result = sink(&sidecar, n);
                done(&sidecar, result);
            }
        }
    }
}

//! The roll's side of opening a photo (register NV8 A, the owner, 15 November 2026: "One click opens a photo").
//! Show all uses the same opening engine while the Library is shown or parked.
//!
//! I1. Once a Show all list opens, its engine session owns the subscription to that walk.
//!     It consumes the roll's publications in order through the final progress and readiness,
//!     across a member reread, a Library visit or a busy worker.
//! I2. Adopting growth installs the neighbours around the current photo before advertising the larger list.
//! I3. The full-rate tick belongs to the first-photo decision, its landing and any unfinished
//!     subscription. Replacing the session or walk, or accepting its final list, releases it.
//! I4. Decide rank zero within the actual cut. Only Folder has folder slices.
//! I5. Both buttons for a folder use its Library order, including a card's own remembered sort.
//!
//! - **The click** ([`wire`]): the roll's pointer layer (`rollpointer`, roll.slint) says each press and each release
//!   of the primary button with its point in the roll's element and whether it was plain (neither Ctrl nor Shift
//!   held). A press names the photo of the tile under it; a plain release on the SAME photo's tile after a plain
//!   press is the click. A point becomes a tile through [`RollView::tile_at`]: the layout's own `tile_at`, in the
//!   snapshot the picture on screen was drawn from, at the roll's position. Ctrl or Shift held at the press, or
//!   another photo's tile at the release: nothing opens.
//! - **Choosing** (stage 5, part A; `roll_choice.rs`): a release with Ctrl or Shift held is said FIRST by
//!   `roll-tile-choose` (its point and the two keys), then as a not-plain release here. When it lands on the tile the
//!   press went down on, it is the reference's selection gesture on that tile (`RollView::choose_at`). A plain press
//!   and a plain release both on no tile (a heading's row, a gap, the padding, below the last row) is a click on the
//!   roll's empty space: the selection ends (`RollView::choose_none`), as a click on the grid dock's empty space.
//! - **The open**: the opening engine's `open_at_rank` with that snapshot and that rank (its caller contract:
//!   `CODEX-B3-step7-engine.md`). It is asynchronous: the Library stays as it is until the engine's list has landed,
//!   and a click on another tile before that asks again (the engine drops the first by itself). A refusal
//!   (`Ok(false)` or an error) changes nothing for the person and writes one line to the log.
//! - **The switch** ([`landed`]): the landing (`folder_opening.rs`) calls it in ONE place, where it has accepted a
//!   Library landing. The landing is a click's when its ticket is not `moving` (the engine marks the landings it asks
//!   for by itself, while a person steps through photos, as `moving`) AND a click's open was taken and has not landed
//!   yet ([`ASKED`]). Then, if the Library is still shown, the photo view is shown through the same function as the
//!   Photo half of the title bar's switch (`show-photo-view`, main_window.slint). Any other landing switches
//!   nothing.
//! - **Compare from the Library** ([`open_to_compare`], [`at_landing`]; the owner, 27 November 2026: a right
//!   press on any photo in the Library has the photo view's two rows "Compare — send to A (left)" and "… to B
//!   (right)", and Falcon switches to the photo view's normal A/B compare, "two chosen photos become A and B"): the
//!   row opens the pressed photo through the SAME way into the engine as a click, and carries a request with it (the
//!   pressed photo, the half, the other photo: each a key of the shown snapshot, the engine's own key space). The
//!   request lives exactly as long as its open: another open the engine takes replaces it, an error drops it, a
//!   refusal leaves an earlier open's own request waiting (that open still lands). The click's landing that switches
//!   takes it ([`landed`]); a landing that does not switch (the Library left) drops it. At the END of that same
//!   landing, after its resets (a fresh list closes Compare), [`at_landing`] finds the two photos in the
//!   landed list and sends them as the photo view's own rows do (`sel-to-compare`): the first frame after the switch
//!   is the compare.
//! - **A row of the view of one photo pressed in the Library** ([`open_for_row`]; the owner, 7 December 2026: "each of
//!   the others belongs to the view of one photo, so choosing it opens the outlined photo in that view and does it
//!   there", and "compare simply takes the user to photo view's compare"): Zoom 1:1,
//!   Photo Grid, Filmstrip, Immersive, View EXIF and Compare A|B (`view_rows.rs`; the Mac's menu bar, the title bar's
//!   Compare button, the Library's menus) open their photo through the same way into the engine as a click, carrying
//!   the row, which lives exactly as the Compare rows' request lives. At the end of the landing [`at_landing`] does the
//!   row there, through the photo view's own row, once; Zoom 1:1 waits for the photo's own picture ([`photo_shown`]),
//!   and a zoom of the person's own that Falcon carries out meanwhile drops it ([`own_zoom`]; the owner, 13 December
//!   2026: "14A"); one Falcon refuses because the picture has not arrived leaves it waiting.
//!   An open the engine refuses or cannot take changes nothing and only writes its line to the log, as a click's.
//! - **"Show all in photo view"** ([`ask_first`], [`ask_unshown`], [`first_tick`]; the owner, 1 December 2026: "add a
//!   photos view button to view them all connected together"): the buttons of that name (the front page's heading and
//!   cards, the Folders panel's open row) ask here for the FIRST photo of their folder's whole list (its folder and
//!   every folder inside it, connected), opened through the SAME way into the engine as a click on its tile, so the
//!   photo view gets the Library's own list (its walk, its cloud rule, its window).
//!   - The title bar asks for this same list. With a photo on screen it carries a [Stay]:
//!     find that file in the settled order, prepare the replacement alongside the current list,
//!     then install only if the person is still there. Without a photo, use the first as below.
//!   - **The Library is never shown for it** (the owner, 1 December 2026, after test build 23: "the new show all in
//!     photo view button still had the library view flashed for a moment before landing in photo view"). Pressed
//!     where the Library is not shown ([`ask_unshown`]), the roll makes the list with the Library staying unshown
//!     (`RollView::unshown`, through [`unshown_folder`]): the screen pressed on stays until the photo view shows the
//!     photo. Pressed while the Library shows ([`ask_first`]: the Folders panel's row over it), the Library stays
//!     until then.
//!   - **At the REAL first photo, as soon as it is known** (the owner, 1 December 2026: "the photo view opens as soon
//!     as the 1st photo arrives, as fast as opening a photo from the file explorer"; and "no, get the real sorting
//!     first, if it is not sorted by name or an already cached sort, otherwise show first photo immediately"): it
//!     opens once no folder still to be read and no date or star still to come can put another photo before the
//!     list's first (`RollSnapshot::first_photo_decided`), in Months and Years too (the list's first photo, whatever
//!     the cards show). The rest of the list then joins behind that photo as the walk goes on (the opening engine
//!     follows the roll's later lists: `RollView::follow_parked_order`), until the engine holds the final list.
//!   - **The ask belongs to one folder**: the one it was made for (a card's, the open folder's), else the folder the
//!     Library shows when the ask is first seen. Before its photo opens it ends without opening when the photo view
//!     opens another folder (or a folder open starts), when the Library, shown, is left or shows another folder, when
//!     an ask made with the Library unshown sees the person show the Library (their later choice stays on screen;
//!     it also ends a card's wait for its folder's remembered order), when the person opens a photo themselves, or
//!     when the list has no photo. The engine keeps its list
//!     across a visit to the Library, until the same walk finishes or a new list takes its place.
//! - **"Show in library view" in the menu of a folder above the open one** ([`show_above`], [`library_above`],
//!   [`end_above`]; the owner, 2 December 2026): pressed while the photo view holds an ordinary list, the Library shows
//!   that folder and the photo view keeps its folder, its list and its photo; nothing is opened. The roll stands at the
//!   photo shown and takes the folder's own order. It lasts while the photo view's list stays that ordinary list.
use crate::{head_service::PhotoKey, library_open::Ticket, roll_model::{CalendarGroup, Cut, RollSnapshot}, roll_view::RollView, ui::MainWindow,
    view_rows::{self, ViewRow}};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

/// The opening engine's entry as the click calls it: the shown snapshot and a rank in it. The app passes
/// `library_open::open_at_rank`; the rows pass one that records.
pub(crate) type Engine = Box<dyn Fn(Arc<RollSnapshot>, usize) -> std::io::Result<bool>>;
/// A press until its release: the identity under it (`None`: no tile) and whether it was plain.
type Pressed = Rc<Cell<Option<(Option<HitIdentity>, bool)>>>;
/// The click's ONE way into the engine (the snapshot and the rank of the tile), as [`wire`] answers it: Enter on the
/// Library's current photo takes it too (`roll_keys`).
pub(crate) type Open = Rc<dyn Fn(Arc<RollSnapshot>, usize)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitIdentity {
    Photo(crate::head_service::PhotoKey),
    Card(Cut, CalendarGroup),
}
fn hit_identity(snapshot: &RollSnapshot, item: usize) -> Option<HitIdentity> {
    if let Some(groups) = snapshot.card_groups() {
        Some(HitIdentity::Card(snapshot.cut, groups.groups.get(item)?.calendar))
    } else { snapshot.photo_for_item(item).map(HitIdentity::Photo) }
}

/// A COMPARE A ROW OF THE LIBRARY'S MENU ASKED FOR, carried by its open: `pressed` goes to `half` (0 A, 1 B) and `other`
/// to the other half. Both are keys of the snapshot the open was asked with (the engine's landed list names its photos
/// by the same keys: `PreparedWindow::keys`), never a place in a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CompareAsk {
    pub(crate) pressed: PhotoKey,
    pub(crate) other: PhotoKey,
    pub(crate) half: i32,
}

/// WHAT AN OPEN FROM THE LIBRARY CARRIES TO ITS LANDING (none for a plain click): the pair of a Compare row of the
/// Library's menu, or a row of the view of one photo pressed while the Library is shown (`view_rows.rs`), which is done
/// on `photo` (a key of the snapshot the open was asked with) once it has landed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LandingAsk {
    Compare(CompareAsk),
    Row { photo: PhotoKey, row: ViewRow },
}

thread_local! {
    /// The engine took a click's open and its list has not landed.
    static ASKED: Cell<bool> = const { Cell::new(false) };
    /// What the open being asked carries, while the engine answers ([`open_carrying`]); `None` for a plain open.
    static STAGED: Cell<Option<LandingAsk>> = const { Cell::new(None) };
    /// What the open the engine took last carries, until its landing ([`landed`]).
    static PENDING: Cell<Option<LandingAsk>> = const { Cell::new(None) };
    /// What the click's landing that switched carries, for the end of that landing ([`at_landing`]).
    static ARMED: Cell<Option<LandingAsk>> = const { Cell::new(None) };
    /// A Zoom 1:1 a press in the Library asked for, waiting at its landed photo for that photo's own picture
    /// ([`photo_shown`]): the list's generation and the photo's place in it at the landing.
    static ZOOM_WAIT: Cell<Option<(u64, usize)>> = const { Cell::new(None) };
    /// The connected-list request, from the press until its own landing or cancellation.
    /// The engine owns subsequent deliveries to that list.
    static FIRST: RefCell<Option<FirstAsk>> = const { RefCell::new(None) };
    /// [`first_open`] is asking the engine for the ask's own photo (that open does not end the ask: [`accept_open`]).
    static FIRST_OPENING: Cell<bool> = const { Cell::new(false) };
    /// The folder of the Library's roll at the last tick ([`first_tick`]), for [`library_at`].
    static AT: RefCell<Option<Rc<std::path::Path>>> = const { RefCell::new(None) };
    /// The whole list whose first photo that ask opens, from [`first_tick`] until [`first_open`] in the same tick.
    static FIRST_READY: RefCell<Option<Arc<RollSnapshot>>> = const { RefCell::new(None) };
    /// A photo's own way into the engine, as [`wire`] made it ([`open_review_photo`]).
    static PHOTO: RefCell<Option<Open>> = const { RefCell::new(None) };
    /// The Library on a folder above the photo view's open folder, over its ordinary list ([`show_above`]).
    static ABOVE: RefCell<Option<Above>> = const { RefCell::new(None) };
    /// The lines said to the log (the rows read them; the log itself writes only when the person turned it on).
    #[cfg(test)]
    pub(crate) static SAID: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn say(line: &str) {
    crate::support::log_event(line);
    #[cfg(test)]
    SAID.with(|s| s.borrow_mut().push(line.to_owned()));
}

/// A REVIEW PANEL TILE'S WAY INTO THE OPENING ENGINE, whatever the roll shows (tiles, or the cards of Months and Years,
/// where a click drills into a card): a double click on a tile of the panel over the Library and its menu's "Open in
/// Photo View" (`roll_review.rs`, `roll_menu.rs`). Pass the currently shown roll and the photo captured from the panel
/// row: it is found again by folder and name in the shown listing, and a filtered, removed or unrelated target does
/// nothing. The same engine ([`wire`]'s), the same refusals and the same switch to the photo view when the list lands
/// ([`landed`]) as a click on a roll tile.
pub(crate) fn open_review_photo(shown: &Arc<RollSnapshot>, photo: crate::roll_model::FilePhoto<'_>) {
    let Some(open) = PHOTO.with(|p| p.borrow().clone()) else { return };
    let Some(photo) = photo.rebind(shown) else { return };
    open(shown.clone(), shown.order.ranks[&photo.key()]);
}

/// The same with the engine handed in (the rows that count what the engine was asked).
#[cfg(test)]
pub(super) fn open_review_with(shown: &Arc<RollSnapshot>, photo: crate::roll_model::FilePhoto<'_>,
    engine: impl FnOnce(Arc<RollSnapshot>, usize) -> std::io::Result<bool>) {
    let Some(photo) = photo.rebind(shown) else { return };
    accept_open(engine(shown.clone(), shown.order.ranks[&photo.key()]));
}

/// The same for a photo held as a MARK's target (the Review tile's menu keeps its photo that way: `roll_menu::Opened`):
/// its owner folder and its name are looked up in the shown roll, as [`FilePhoto::rebind`] does for a tile; a photo
/// that left, or that the roll does not show, opens nothing.
pub(crate) fn open_review_mark(shown: &Arc<RollSnapshot>, photo: crate::roll_model::MarkPhoto<'_>) {
    let Some(open) = PHOTO.with(|p| p.borrow().clone()) else { return };
    let origin = photo.node();
    let mut bound = shown.marks_by_name(1);
    let name = origin.record.name(photo.key().row as usize);
    let Some(key) = bound.push_named(photo.key().folder, origin.record.folder, name, true) else { return };
    open(shown.clone(), shown.order.ranks[&key]);
}

/// The other photo of the Compare the open being asked carries (the engine keeps it through a rebuild of its order).
pub(crate) fn compare_partner() -> Option<PhotoKey> {
    match STAGED.with(Cell::get) {
        Some(LandingAsk::Compare(ask)) => Some(ask.other),
        _ => None,
    }
}

/// A ROW OF THE LIBRARY'S MENU ASKS FOR COMPARE: the pressed photo (`ask.pressed`, at `rank` of `shown`) opens through
/// the photo's own way into the engine ([`wire`]'s, as "Open in Photo View"), carrying `ask` to its landing.
pub(crate) fn open_to_compare(shown: &Arc<RollSnapshot>, rank: usize, ask: CompareAsk) {
    open_carrying(shown, rank, LandingAsk::Compare(ask));
}

/// A ROW OF THE VIEW OF ONE PHOTO PRESSED WHILE THE LIBRARY IS SHOWN (`view_rows.rs`: the Mac's menu bar, the title bar's
/// Compare button, the Library's menus): the photo at `rank` of `shown` opens through the photo's own way into the
/// engine, as a click on its tile, and `row` is done there once it has landed ([`at_landing`]).
pub(crate) fn open_for_row(shown: &Arc<RollSnapshot>, rank: usize, row: ViewRow) {
    let Some(&photo) = shown.order.photos.get(rank) else { return };
    open_carrying(shown, rank, LandingAsk::Row { photo, row });
}

fn open_carrying(shown: &Arc<RollSnapshot>, rank: usize, ask: LandingAsk) {
    let Some(open) = PHOTO.with(|p| p.borrow().clone()) else { return };
    STAGED.with(|s| s.set(Some(ask)));
    open(shown.clone(), rank);
    STAGED.with(|s| s.set(None));
}

/// "SHOW ALL IN PHOTO VIEW" WAS PRESSED WHILE THE LIBRARY SHOWS (the Folders panel's open row over it): the list's first
/// photo opens once it is decided ([`first_tick`]). `folder`: the folder the ask is for; `None`: the folder the Library
/// shows when the ask is first seen there.
pub(crate) fn ask_first(folder: Option<std::path::PathBuf>) {
    FIRST.with(|f| *f.borrow_mut() = Some(FirstAsk { folder, origin: None, order: TargetOrder::Current, stay: None, source: ListSource::Library, seen: false, astray: 0, opened: false }));
}

/// "SHOW ALL IN PHOTO VIEW" WAS PRESSED WHERE THE LIBRARY IS NOT SHOWN (the front page's heading or a card, the Folders
/// panel's open row over the photo view): `folder`'s list is made with the Library staying unshown ([`unshown_folder`]),
/// and its chosen photo opens once it is decided. `origin`: the folder the photo view has open at the press.
pub(crate) fn ask_unshown(folder: std::path::PathBuf, origin: Option<std::path::PathBuf>, stay: Option<Stay>) {
    FIRST.with(|f| *f.borrow_mut() = Some(FirstAsk { folder: Some(folder), origin, order: TargetOrder::Current, stay, source: ListSource::Photo, seen: false, astray: 0, opened: false }));
}

/// An unshown open on a different root reads that root's remembered order on a worker. Keep both
/// the reply and its eventual menu change on the request that owns them.
enum TargetOrder {
    Current,
    /// A parent name or Back/Forward press while the photo's own list is still being discovered.
    /// No order read or walk until the final list confirms this photo.
    AfterDiscovery(Vec<(String, String)>, usize),
    Reading(OrderRead),
    Resolved(crate::roll_model::PhotoSort, bool),
}

pub(crate) fn after_discovery(folder: std::path::PathBuf, origin: Option<std::path::PathBuf>, stay: Stay,
    remembered: Vec<(String, String)>, cap: usize, over_library: bool) {
    ask_unshown(folder, origin, Some(stay));
    FIRST.with(|f| {
        if let Some(ask) = f.borrow_mut().as_mut() {
            ask.order = TargetOrder::AfterDiscovery(remembered, cap);
            if over_library { ask.source = ListSource::BehindLibrary; }
        }
    });
}

pub(crate) fn ask_target(folder: std::path::PathBuf, origin: Option<std::path::PathBuf>, stay: Option<Stay>,
    remembered: Vec<(String, String)>, cap: usize, over_library: bool) {
    let read = read_order(folder.clone(), remembered, cap);
    ask_unshown(folder, origin, stay);
    FIRST.with(|first| {
        if let Some(first) = first.borrow_mut().as_mut() {
            first.order = TargetOrder::Reading(read);
            if over_library { first.source = ListSource::BehindLibrary; }
        }
    });
}

/// A folder's own order (its sort, and whether it has review data), as the worker reads it ([`read_order`]).
type FolderOrder = (crate::roll_model::PhotoSort, bool);

/// HOW LONG A LIST WAITS FOR ITS FOLDER'S OWN ORDER (the Library on a folder above the open one, [`show_above`]; a
/// card's "Show all in photo view", [`ask_target`]) before it goes on with the order Falcon decides without the disk
/// ([`OrderRead::fallback`]). The same wait as an open's for its date read (`sort_order::TAKEN_WAIT`, 1.5 s): an order
/// read before a list is shown, after which the list comes in a stand-in order. On a healthy disk the read is two small
/// files and answers long before it; a drive that hangs costs this, never an empty Library.
fn order_wait() -> std::time::Duration {
    #[cfg(test)]
    if let Some(wait) = ORDER_WAIT.with(Cell::get) { return wait; }
    crate::support::TAKEN_WAIT
}

#[cfg(test)]
thread_local! {
    /// The rows' wait in place of [`order_wait`]'s (`None`: the real one).
    pub(crate) static ORDER_WAIT: Cell<Option<std::time::Duration>> = const { Cell::new(None) };
    /// The rows' order reader in place of the worker (`None`: the worker): the reply's receiver, or the worker that
    /// could not start.
    #[allow(clippy::type_complexity)]
    pub(crate) static READER: RefCell<Option<Box<dyn Fn(&std::path::Path) -> std::io::Result<std::sync::mpsc::Receiver<FolderOrder>>>>> =
        const { RefCell::new(None) };
}

/// A folder's own order, while the worker reads it ([`read_order`]).
struct OrderRead {
    /// The worker's reply; `None`: the worker could not start.
    receive: Option<std::sync::mpsc::Receiver<FolderOrder>>,
    /// When the read began (a second press on the same folder reads again within the first one's wait: [`show_above`]).
    since: std::time::Instant,
    /// The order Falcon decides for that folder without the disk: `resolve_sort_spec` with no folder attribute (the
    /// remembered list, else by name), and the review data flag of a folder that was not read (none).
    fallback: FolderOrder,
}

impl OrderRead {
    /// The folder's order once it is decided: the worker's reply; the fallback when the worker could not start, ended
    /// without a reply (the folder or its review file could not be read now: `review_peek::order_peek`), or did not
    /// answer within [`order_wait`]. `None` while the reply may still come. The caller drops the read once it has an
    /// answer, so a reply that comes later is never seen.
    fn poll(&self) -> Option<FolderOrder> {
        use std::sync::mpsc::TryRecvError;
        let Some(receive) = &self.receive else { return Some(self.fallback) };
        match receive.try_recv() {
            Ok(order) => Some(order),
            Err(TryRecvError::Disconnected) => {
                say("library: the folder's sort read ended without an answer; the list takes the order kept for it without the disk");
                Some(self.fallback)
            }
            Err(TryRecvError::Empty) if self.since.elapsed() >= order_wait() => {
                say("library: the folder's sort read did not answer in time; the list takes the order kept for it without the disk");
                Some(self.fallback)
            }
            Err(TryRecvError::Empty) => None,
        }
    }
}

/// A folder's own Library order (its sort and whether it has review data), read on a worker with the same preference
/// order as an ordinary open of it (`resolve_sort_spec`): the folder's own remembered sort, else the remembered list,
/// else by name.
/// The worker never downloads a cloud-only file: it refuses the Mac's dataless files as the walk's threads do, and takes
/// the review data verdict and the file through the guarded metadata path first (`review_peek::order_peek`); a folder
/// or review file it cannot read now gives no reply. The waiting side takes the fallback then, or after
/// [`order_wait`] ([`OrderRead::poll`]).
fn read_order(dir: std::path::PathBuf, remembered: Vec<(String, String)>, cap: usize) -> OrderRead {
    let spelling = dir.to_string_lossy().into_owned();
    let fallback = (crate::support::resolve_sort_spec(None, &remembered, &spelling, cap), false);
    let since = std::time::Instant::now();
    #[cfg(test)]
    if let Some(receive) = READER.with(|r| r.borrow().as_ref().map(|read| read(&dir))) {
        return OrderRead { receive: receive.ok(), since, fallback };
    }
    let (send, receive) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new().name("falcon-target-order".into()).spawn(move || {
        // No reply where the policy could not be set (the waiting side takes the fallback), as the folder look's
        // worker does (`falcon_decode::walk::landing`).
        if !falcon_decode::walk::refuse_cloud_downloads_on_this_thread() { return; }
        let Ok((journal, attr)) = crate::review_peek::order_peek(&dir, cap > 0) else { return };
        let sort = crate::support::resolve_sort_spec(attr.as_deref(), &remembered, &spelling, cap);
        let _ = send.send((sort, journal));
    });
    let receive = started.map_err(|e| say(&format!("library: could not start the folder's sort read ({e})"))).ok().map(|_| receive);
    OrderRead { receive, since, fallback }
}

/// The live sort belongs to the displayed folder. A different target supplies its own without
/// changing the displayed folder's menu before the successful landing.
pub(crate) fn unshown_sort(live: crate::roll_model::PhotoSort) -> Option<crate::roll_model::PhotoSort> {
    FIRST.with(|first| {
        let mut first = first.borrow_mut();
        let Some(ask) = first.as_mut() else { return Some(live) };
        match &ask.order {
            TargetOrder::Current | TargetOrder::AfterDiscovery(..) => Some(live),
            TargetOrder::Resolved(sort, _) => Some(*sort),
            TargetOrder::Reading(read) => {
                let (sort, journal) = read.poll()?;
                ask.order = TargetOrder::Resolved(sort, journal);
                Some(sort)
            }
        }
    })
}

/// The title bar's landing. Capture the file proof before changing the roll, including when the
/// current photo belongs to a different connected list (its PhotoKey is local to that walk).
pub(crate) struct Stay {
    target: StayTarget,
    unchanged: Box<dyn Fn() -> bool>,
    preparing: Option<Box<crate::library_open::OpenSession>>,
}

enum StayTarget {
    Sibling { previous: bool, empty: Box<dyn Fn()> },
    Shown { photo: crate::roll_stand::Shown, require_match: bool },
    History {
        file: std::path::PathBuf,
        front_page: bool,
        landed: Box<dyn FnOnce()>,
        open_folder: Box<dyn FnOnce()>,
        missing: bool,
    },
}

impl Stay {
    pub(crate) fn at_sibling(mut self, previous: bool, empty: impl Fn() + 'static) -> Self {
        self.target = StayTarget::Sibling { previous, empty: Box::new(empty) };
        self
    }

    pub(crate) fn new(shot: &crate::Shot, unchanged: impl Fn() -> bool + 'static) -> Option<Self> {
        let folder = crate::identity::primary_path(shot)?.parent()?.to_owned();
        let shown = crate::roll_stand::Shown::Within(folder, shot.name.clone(), crate::roll_stand::Sources::of(shot));
        Some(Self { target: StayTarget::Shown { photo: shown, require_match: false }, unchanged: Box::new(unchanged), preparing: None })
    }

    pub(crate) fn exact_visit(&self) -> bool {
        matches!(self.target, StayTarget::Shown { require_match: true, .. } | StayTarget::History { .. })
    }

    pub(crate) fn during_visit(mut self, same_scan: impl Fn() -> bool + 'static) -> Self {
        let unchanged = self.unchanged;
        self.unchanged = Box::new(move || same_scan() && unchanged());
        self
    }

    pub(crate) fn requiring_match(mut self) -> Self {
        if let StayTarget::Shown { require_match, .. } = &mut self.target { *require_match = true; }
        self
    }

    pub(crate) fn history(file: std::path::PathBuf, current: Option<Self>, front_page: bool,
        landed: impl FnOnce() + 'static, open_folder: impl FnOnce() + 'static) -> Self {
        let target = StayTarget::History { file, front_page, landed: Box::new(landed), open_folder: Box::new(open_folder), missing: false };
        let unchanged = current.map_or_else(|| Box::new(|| true) as Box<dyn Fn() -> bool>, |s| s.unchanged);
        Self { target, unchanged, preparing: None }
    }
}

/// The file a visit kept is the primary file of the pair. Resolve it against the final walk,
/// without assuming the stem is the row name or a key from the old walk still names this photo.
fn history_rank(list: &RollSnapshot, file: &std::path::Path) -> Option<usize> {
    let (folder, leaf) = (file.parent()?, file.file_name()?);
    let node = list.folders.values().find(|node| node.path.as_path() == folder)?;
    let row = (0..node.record.len()).find(|&row| node.record.primary_leaf(row) == Some(leaf))?;
    list.order.ranks.get(&PhotoKey { folder: node.ix, row: row as u32 }).copied()
}

/// While another roll is being made, its root and the root of the list on screen can differ.
pub(crate) fn installed_root() -> Option<Arc<std::path::PathBuf>> {
    let session = crate::library_open::session()?;
    let opening = session.try_borrow().ok()?;
    opening.installed_session()?;
    opening.root()
}

/// A second press for the list on screen still supersedes any unfinished request.
pub(crate) fn already_connected(target: &std::path::Path) -> bool {
    // A reveal can add neighbouring branches without listing loose photos at their parent.
    // Neither the original walk alone nor its new heading then describes a full folder open.
    if crate::library_open::library_installed() && crate::library_open::session().is_some_and(|session| {
        session.try_borrow().is_ok_and(|opening| opening.installed_session().is_some()
            && opening.scope_root().is_some_and(|p| crate::row_menu::same_folder(p, target))
            && opening.root().is_some_and(|p| crate::row_menu::same_folder(&p, target)))
    }) {
        end_first();
        return true;
    }
    false
}

pub(crate) fn staying() -> bool {
    FIRST.with(|f| f.borrow().as_ref().is_some_and(|ask| ask.stay.is_some()))
}

#[cfg(test)]
pub(crate) fn stay_prepared() -> bool {
    FIRST.with(|f| f.borrow().as_ref().is_some_and(|ask| ask.stay.as_ref().is_some_and(|s| s.preparing.is_some())))
}

/// Called before polling the installed window, even on the tick when its replacement is ready.
/// A late navigation must leave the old list (and its ranks and arrow keys) fully usable.
pub(crate) fn poll_stay(app: &MainWindow, opening: &RefCell<crate::library_open::OpenSession>, in_flight: bool)
    -> Option<crate::library_open::ReadyWindow> {
    let (next, ready) = FIRST.with(|f| {
        let mut first = f.borrow_mut();
        let ask = first.as_mut()?;
        let stay = ask.stay.as_mut()?;
        let front_page = matches!(stay.target, StayTarget::History { front_page: true, .. });
        if in_flight && !matches!(ask.order, TargetOrder::AfterDiscovery(..))
            || app.get_library_mounted() != (ask.source == ListSource::BehindLibrary)
            || app.get_front_page_open() != front_page || !(stay.unchanged)() {
            *first = None;
            return None;
        }
        if let TargetOrder::AfterDiscovery(remembered, cap) = &mut ask.order {
            if in_flight || app.get_opening_photo() { return None; }
            ask.order = TargetOrder::Reading(read_order(ask.folder.clone()?, std::mem::take(remembered), *cap));
            return None;
        }
        let ready = stay.preparing.as_mut()?.poll_with_holds(None, Default::default())?;
        Some((stay.preparing.take()?, ready))
    })?;
    opening.borrow_mut().replace_with(*next);
    FIRST_OPENING.with(|o| o.set(true));
    accept_open(Ok(true));
    FIRST_OPENING.with(|o| o.set(false));
    Some(ready)
}

/// Wait for the order to settle before looking up the photo. A missing or ambiguous match can
/// only be decided once every folder is known. Do the path search once, never every frame.
fn prepare_stay(app: &MainWindow, list: Arc<RollSnapshot>) {
    if !list.list_final() { return; }
    let preparing = FIRST.with(|f| {
        let mut first = f.borrow_mut();
        let ask = first.as_mut()?;
        let stay = ask.stay.as_mut()?;
        let rank = match &mut stay.target {
            // A late child can change the last photo, so both directions use the settled list.
            StayTarget::Sibling { previous, empty } => {
                let Some(last) = list.order.photos.len().checked_sub(1) else {
                    empty();
                    return None;
                };
                if *previous { last } else { 0 }
            }
            StayTarget::History { file, missing, .. } => {
                let Some(rank) = history_rank(&list, file) else {
                    // first_open will release the request and the borrowed roll before reopening.
                    *missing = true;
                    return Some(());
                };
                rank
            }
            StayTarget::Shown { photo: shown, require_match } => {
                let rank = shown.parked_key(&list).and_then(|key| list.order.ranks.get(&key).copied());
                if *require_match && rank.is_none() {
                    crate::roll_view::choice::say(app, crate::i18n::tr("This photo isn’t in the parent folder’s list."));
                    return None;
                }
                // The open folder's ordinary list is already the connected one when no photo lies in a folder inside it
                // (it has no folders, or none of them holds a photo): nothing is swapped, so zoom and Compare stay.
                let own = ask.origin.as_deref().zip(ask.folder.as_deref()).is_some_and(|(open, target)| crate::row_menu::same_folder(open, target));
                if rank.is_some() && !crate::library_open::library_installed() && own
                    && list.order.photos.iter().all(|key| key.folder == 0) {
                    return None;
                }
                rank.unwrap_or(0)
            }
        };
        let mut next = Box::new(crate::library_open::session()?.borrow().replacement());
        match next.open_with_partner(list, rank, None) {
            Ok(true) => {
                stay.preparing = Some(next);
                ask.opened = true;
                Some(())
            }
            Ok(false) => None,
            Err(e) => { say(&format!("library: could not prepare the connected list: {e}")); None }
        }
    });
    if preparing.is_none() { end_first(); }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListSource {
    /// The Library already showing this folder.
    Library,
    /// The parked roll, while the photo or front page stays on screen.
    Photo,
    /// Another folder's list made alongside the visible Library.
    BehindLibrary,
}

pub(crate) fn behind_library() -> Option<std::path::PathBuf> {
    FIRST.with(|f| f.borrow().as_ref().filter(|ask| ask.source == ListSource::BehindLibrary
        && !matches!(ask.order, TargetOrder::AfterDiscovery(..)))?.folder.clone())
}

/// A "Show all in photo view".
struct FirstAsk {
    /// None opens the first photo, as the panel and front page always do.
    stay: Option<Stay>,
    order: TargetOrder,
    /// The folder it is for (`None` until the Library's folder is first seen).
    folder: Option<std::path::PathBuf>,
    /// The folder the photo view had open at an unshown press (`None`: none, or the press was over the Library).
    origin: Option<std::path::PathBuf>,
    source: ListSource,
    /// The Library's roll has been on that folder.
    seen: bool,
    /// Ticks in a row the Library showed another folder with no open on its way, before it showed the asked one.
    astray: u8,
    /// Its photo was asked of the engine. A first-photo landing can keep joining behind it.
    opened: bool,
}

/// Ticks the Library may show another folder, with no open on its way, before an ask for a folder that was never
/// shown ends (the open's landing and the Library's move to its folder are not one step).
const ASTRAY: u8 = 3;

pub(crate) fn cancel_visit() {
    FIRST.with(|f| { f.borrow_mut().take_if(|ask| ask.stay.as_ref().is_some_and(Stay::exact_visit)); });
}

pub(crate) fn end_first() {
    FIRST.with(|f| *f.borrow_mut() = None);
}

/// Stay declined an already prepared Library list. No landing will consume
/// its click, Compare or zoom request.
pub(crate) fn cancel_open() {
    end_first();
    ASKED.with(|asked| asked.set(false));
    PENDING.with(|pending| pending.set(None));
}

/// Whether an ask is live, waiting or with its list still joining (for the rows).
#[cfg(test)]
pub(crate) fn first_asked() -> bool {
    pending()
}

/// A "Show all in photo view" is live (`frame_control`: the tick stays at its full rate, since each tick installs the
/// walk's arrivals and finds the requested photo).
pub(crate) fn pending() -> bool {
    first_asked_now() || crate::library_open::session().is_some_and(|s| s.borrow().joining())
}

fn joining_root() -> Option<Arc<std::path::PathBuf>> {
    crate::library_open::session()?.try_borrow().ok()?.joining_root()
}

/// The folder of the Library's roll, shown or parked, as of the last tick.
pub(crate) fn library_at() -> Option<Rc<std::path::Path>> {
    AT.with(|a| a.borrow().clone())
}

/// The folder whose list the roll makes while the Library is not shown (`library_bridge::frame_title`, before the roll's
/// frame): an unshown ask's, and once its photo was asked for, any ask's while its list joins. `None` while the Library
/// is shown (`mounted`): the shown roll makes its own list.
pub(crate) fn unshown_folder(mounted: bool) -> Option<std::path::PathBuf> {
    if mounted { return None; }
    FIRST.with(|f| f.borrow().as_ref().filter(|a| !matches!(a.order, TargetOrder::AfterDiscovery(..))
        && (a.source == ListSource::Photo || a.opened)).and_then(|a| a.folder.clone()))
        .or_else(|| joining_root().map(|root| (*root).clone()))
}

/// "Show in library view" in the title bar menu of a folder above the open one, pressed while the photo view holds an
/// ordinary list ([`show_above`]).
struct Above {
    /// The folder the Library shows.
    folder: Rc<std::path::Path>,
    /// The photo view's open folder at the press: the Library stays on `folder` while it stays open with its ordinary
    /// list.
    open: std::path::PathBuf,
    /// `folder`'s own order, while it is read ([`read_order`]); `None` once the roll has an order for `folder` (its
    /// own, or the fallback: [`OrderRead::poll`]).
    order: Option<OrderRead>,
    /// Whether the open folder has review data (the roll's `roll-root-has-journal` before the press), given back with
    /// its order when this ends ([`end_above`]).
    journal: bool,
    /// The person picked a sort in this Library while `folder`'s order was read ([`sort_picked`]): the order that
    /// comes then does not replace their pick.
    picked: bool,
}

/// "SHOW IN LIBRARY VIEW" IN THE MENU OF A FOLDER ABOVE THE OPEN ONE, WHILE THE PHOTO VIEW HOLDS AN ORDINARY LIST
/// (`folder_opening::wire_front`; the owner, 2 December 2026, way B: "a new way to show the Library on "2026" while
/// the photo view stays on "Event 02", and a search for the photo inside the folders of "2026""): the Library shows
/// `folder` (`roll_view::library_folder`, through [`library_above`]) and nothing is opened. Its roll stands at the
/// photo shown, found by its folder and name (`roll_stand::Shown::Within`). The roll takes `folder`'s own order, read on
/// a worker as an ordinary open of it reads it ([`read_order`]); it starts once that is in, or with the order Falcon
/// decides without the disk once the read cannot answer ([`OrderRead::poll`]). The same folder pressed again while its
/// order is still read reads it again (within the first press's wait). `open`: the photo view's open folder.
pub(crate) fn show_above(app: &MainWindow, folder: std::path::PathBuf, open: std::path::PathBuf,
    remembered: Vec<(String, String)>, cap: usize) {
    // The live state for this open folder: whether it is on `folder`, when `folder`'s read began (`None`: the roll has
    // its order), the open folder's review data flag, and the person's pick.
    let kept = ABOVE.with(|a| a.borrow().as_ref().filter(|a| a.open == open).map(|a|
        (crate::row_menu::same_folder(&a.folder, &folder), a.order.as_ref().map(|o| o.since), a.journal, a.picked)));
    if kept.is_some_and(|(same, since, ..)| same && since.is_none()) { return; } // that folder again: it keeps its order
    let journal = kept.map_or_else(|| app.get_roll_root_has_journal(), |(_, _, journal, _)| journal);
    let mut order = read_order(folder.clone(), remembered, cap);
    let again = kept.filter(|(same, ..)| *same);
    if let Some((_, Some(since), _, _)) = again { order.since = since; }
    let picked = again.is_some_and(|(.., picked)| picked);
    ABOVE.with(|a| *a.borrow_mut() = Some(Above { folder: folder.into(), open, order: Some(order), journal, picked }));
}

/// A sort picked in the Library (`folder_opening.rs`, the Library's branch of the sort pick, before it gives the pick
/// to the roll): while the order of [`show_above`]'s folder is still read, that order does not replace the pick.
pub(crate) fn sort_picked() {
    ABOVE.with(|a| if let Some(above) = a.borrow_mut().as_mut() { above.picked = true; });
}

/// The folder [`show_above`] showed the Library on, while it lasts, and whether its order is still being read (the
/// roll waits for it). Once a frame, before the roll's (`library_bridge::frame_title`). `open`: the photo view's open
/// folder; `library_list`: whether its list is one the Library opened. It ends when the photo view's list becomes the
/// Library's (a photo opened from that Library: the roll's order stays, the list's own) or another folder is open (its
/// landing gave the roll that folder's order). Its order, once decided (its own, or the fallback:
/// [`OrderRead::poll`]), is given to the roll here, through the window's settings the roll follows
/// (`roll-folder-sort-*`), as a landing gives them; a sort the person picked meanwhile stays. The read is dropped then,
/// so a reply that comes after the roll started with the fallback is never applied.
pub(crate) fn library_above(app: &MainWindow, open: Option<&std::path::Path>, library_list: bool) -> Option<(Rc<std::path::Path>, bool)> {
    ABOVE.with(|a| {
        let mut above = a.borrow_mut();
        let live = above.as_mut().filter(|a| !library_list && open == Some(a.open.as_path()))?;
        if let Some(((method, desc), journal)) = live.order.as_ref().and_then(OrderRead::poll) {
            if !live.picked {
                app.set_roll_folder_sort_method(method.as_i32());
                app.set_roll_folder_sort_desc(desc);
            }
            app.set_roll_root_has_journal(journal);
            live.order = None;
        }
        Some((live.folder.clone(), live.order.is_some()))
    }).or_else(|| {
        ABOVE.with(|a| *a.borrow_mut() = None);
        None
    })
}

/// History can see the higher folder before its roll starts. While the order read is live, its view is provisional.
pub(crate) fn above_order_pending(folder: &std::path::Path) -> bool {
    ABOVE.with(|a| a.borrow().as_ref().is_some_and(|above| above.order.is_some() && &*above.folder == folder))
}

/// The folder the Library shows, or would show were the title bar's Library half pressed now: `roll_view::library_folder`'s
/// answer from the roll's folder as of the last tick ([`library_at`]) and a live [`show_above`] (its folder while the
/// photo view keeps `open` with an ordinary list). `open`: the photo view's open folder. Back and Forward to the same
/// folder's Library take the switch only when this is that folder (`folder_opening::wire_nav`).
pub(crate) fn switch_library(open: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let installed = crate::library_open::library_installed();
    let roll = library_at();
    let above = ABOVE.with(|a| a.borrow().as_ref()
        .filter(|a| !installed && open == Some(a.open.as_path())).map(|a| a.folder.clone()));
    crate::roll_view::library_folder(open, installed, roll.as_deref(), above.as_deref()).map(std::path::Path::to_path_buf)
}

/// Whether the Library stands on a folder above `open` ([`show_above`]): the roll's order is that folder's, so an
/// ordinary landing of `open` or a pick of its order in the photo view leaves the roll's order alone.
pub(crate) fn above(open: &std::path::Path) -> bool {
    ABOVE.with(|a| a.borrow().as_ref().is_some_and(|a| a.open == open))
}

/// Whether [`show_above`]'s Library is live (the photo shown is then found by its folder: `roll_stand::shown`).
pub(crate) fn above_live() -> bool {
    ABOVE.with(|a| a.borrow().is_some())
}

/// The person chose otherwise (an ordinary open begins; the open folder's own "Show all in library" or "Show all in
/// photo view" over the photo view): [`show_above`]'s Library ends and the roll's order is the open folder's again
/// (the photo view's own order, and its review data flag as it was).
pub(crate) fn end_above(app: &MainWindow) {
    let Some(above) = ABOVE.with(|a| a.borrow_mut().take()) else { return };
    app.set_roll_folder_sort_method(app.get_sort_method());
    app.set_roll_folder_sort_desc(app.get_sort_desc());
    app.set_roll_root_has_journal(above.journal);
}

/// Once a frame, after the roll's own (`library_bridge::frame_title`): a waiting "Show all in photo view" takes its list
/// for its first photo once that photo is decided (`RollSnapshot::first_photo_decided`): before that, an unread folder,
/// date or star could still put another photo first. [`first_open`] opens it, after the tick has let go of the roll.
/// A title bar press with a photo instead waits for the settled order and stages the matching
/// file (only the menu and active double click allow a first-photo fallback). Only `poll_stay` can accept that replacement.
/// While the engine is subscribed, also offer this frame's list. `in_flight` describes an explicit
/// folder open. `open` is the folder currently open in the photo view.
///
/// Then the roll's picture is told whether an ask on its folder still waits for its first photo: the reads that photo
/// waits on are not work ahead (`ThumbService::await_first`).
pub(crate) fn first_tick(app: &MainWindow, roll: &RollView, in_flight: bool, open: Option<&std::path::Path>) {
    first_step(app, roll, in_flight, open);
    roll.await_first(waiting_for_first());
}

pub(crate) fn waiting_for_first() -> bool {
    FIRST.with(|f| f.borrow().as_ref().is_some_and(|ask| ask.seen && !ask.opened))
}
fn first_step(app: &MainWindow, roll: &RollView, in_flight: bool, open: Option<&std::path::Path>) {
    use crate::roll_model::Progress;
    let at = roll.folder();
    AT.with(|a| a.borrow_mut().clone_from(&at));
    // A menu over the Library can be preparing another folder without moving the visible roll.
    let at = roll.behind_folder().or(at);
    if let Some(session) = crate::library_open::session() {
        let mut engine = session.borrow_mut();
        if engine.joining() { engine.observe_join(at.as_deref(), roll.list()); }
    }
    let Some((opened, deferred)) = FIRST.with(|f| f.borrow().as_ref().map(|a|
        (a.opened, matches!(a.order, TargetOrder::AfterDiscovery(..))))) else { return };
    let mounted = app.get_library_mounted();
    if opened {
        let left = FIRST.with(|f| f.borrow().as_ref().is_some_and(|ask| {
            !ask.folder.as_deref().zip(at.as_deref()).is_some_and(|(a,b)| crate::row_menu::same_folder(a,b))
        }));
        if left || in_flight { end_first(); }
        return;
    }
    // Discovery has no target walk yet, so there is no roll to match or time out.
    if deferred {
        if FIRST.with(|f| f.borrow().as_ref().is_some_and(|a| a.origin.as_deref() != open)) { end_first(); }
        return;
    }
    // Before its photo opens: an unshown ask ends when the person shows the Library, or when the photo view opens
    // another folder (or starts to); a shown one when the Library is left.
    let left = FIRST.with(|f| f.borrow().as_ref().is_some_and(|ask| if ask.source == ListSource::Photo {
        mounted || in_flight || !match (&ask.origin, open) {
            (Some(origin), Some(open)) => crate::row_menu::same_folder(origin, open),
            (origin, open) => origin.is_none() && open.is_none(),
        }
    } else { !mounted || ask.source == ListSource::BehindLibrary && in_flight }));
    if left {
        end_first();
        say("library: show all in photo view: another folder was opened, or the Library was shown or left");
        return;
    }
    // The ask's folder against the roll's: the same (go on), not yet (wait), or another (the ask is over).
    let on_it = FIRST.with(|f| {
        let mut ask = f.borrow_mut();
        let ask = ask.as_mut()?;
        let same = match (&ask.folder, &at) {
            (Some(folder), Some(at)) => crate::row_menu::same_folder(folder, at),
            (None, Some(at)) if !roll.is_held() => {
                ask.folder = Some(at.to_path_buf());
                true
            }
            _ => false,
        };
        if same {
            (ask.seen, ask.astray) = (true, 0);
            return Some(true);
        }
        if matches!(ask.order, TargetOrder::Reading(_)) { return Some(false); }
        if ask.seen { return None; } // the roll was on it, and is on another folder (or none) now
        if ask.folder.is_none() || in_flight || roll.is_held() {
            ask.astray = 0;
            return Some(false);
        }
        ask.astray += 1;
        (ask.astray < ASTRAY).then_some(false) // its folder did not open
    });
    match on_it {
        Some(true) => {}
        Some(false) => return,
        None => {
            end_first();
            say("library: show all in photo view: the Library shows another folder");
            return;
        }
    }
    let Some(list) = roll.list() else { return };
    if staying() {
        prepare_stay(app, list);
    } else if list.first_photo_decided() {
        FIRST.with(|f| if let Some(ask) = f.borrow_mut().as_mut() { ask.opened = true; });
        FIRST_READY.with(|r| *r.borrow_mut() = Some(list));
    } else if list.progress != Progress::Walking && list.order.photos.is_empty() {
        end_first();
        say("library: show all in photo view: the list has no photo to open");
    }
}

fn first_asked_now() -> bool {
    FIRST.with(|f| f.borrow().is_some())
}

/// Whether the engine has taken an open from the Library (a click or Enter on a tile, a row's open) whose list has not
/// landed yet ([`ASKED`]): a photo is opening from the moment Falcon takes the click as an open, before the window's
/// `opening-photo` (set once the list starts to land). "Select new / edited" waits for it (`roll_select_new.rs`).
pub(crate) fn open_taken() -> bool {
    ASKED.with(Cell::get)
}

/// After the roll and folder have been released, open a missing visit's folder or the first photo.
pub(crate) fn first_open() {
    let missing = FIRST.with(|f| f.borrow_mut().take_if(|ask| {
        matches!(ask.stay.as_ref().map(|s| &s.target), Some(StayTarget::History { missing: true, .. }))
    }));
    if let Some(Stay { target: StayTarget::History { open_folder, .. }, unchanged, .. }) = missing.and_then(|ask| ask.stay) {
        if unchanged() { open_folder(); }
        return;
    }
    let Some(shown) = FIRST_READY.with(|r| r.borrow_mut().take()) else { return };
    if let Some(open) = PHOTO.with(|p| p.borrow().clone()) {
        FIRST_OPENING.with(|o| o.set(true));
        open(shown, 0);
        FIRST_OPENING.with(|o| o.set(false));
    }
}

fn accept_open(result: std::io::Result<bool>) {
    // Any open asked of the engine ends a "Show all in photo view" (the person opened a photo themselves), but the ask's
    // own photo taken: its list goes on joining.
    if FIRST_OPENING.with(Cell::get) && matches!(result, Ok(true)) {
        if let Some(session) = crate::library_open::session() { session.borrow_mut().begin_join(); }
    } else { end_first(); }
    let staged = STAGED.with(Cell::take);
    match result {
        Ok(true) => {
            ASKED.with(|a| a.set(true));
            // The open the engine works on now: what it carries, or nothing (a plain open replaces an earlier open's,
            // and a Zoom 1:1 still waiting for an earlier photo's picture).
            PENDING.with(|p| p.set(staged));
            ZOOM_WAIT.with(|w| w.set(None));
        }
        // Refused before the engine changed anything: an earlier click's open, if one waits, still lands (with its
        // own compare, if it carries one).
        Ok(false) => say("library: a click on a tile was not opened: the opening engine refused it"),
        Err(e) => {
            ASKED.with(|a| a.set(false)); // the engine had already dropped what it was preparing
            // Its request goes with it (without `ASKED` no landing would take it, and the next open replaces it; it is
            // not kept beside a dead open).
            PENDING.with(|p| p.set(None));
            say(&format!("library: a click on a tile was not opened: {e}"));
        }
    }
}

/// Wires the roll's pointer layer to the view and the engine (once, where the view is made). The answer is the
/// click's way into the engine, for Enter (`roll_keys::wire`).
pub(crate) fn wire(app: &MainWindow, roll: &Rc<RefCell<RollView>>, engine: Engine) -> Open {
    use slint::ComponentHandle;
    crate::roll_view::wire_hover(app, roll);
    // One answer to the engine's reply for every way in (a roll tile, a Review panel tile): `accept_open`.
    let photo: Open = Rc::new(move |snapshot: Arc<RollSnapshot>, rank: usize| accept_open(engine(snapshot, rank)));
    PHOTO.with(|p| *p.borrow_mut() = Some(photo.clone()));
    let (window, cards) = (app.as_weak(), roll.clone());
    let open: Open = Rc::new(move |snapshot: Arc<RollSnapshot>, rank: usize| {
        if snapshot.cards() {
            if let Some(app) = window.upgrade() { cards.borrow_mut().drill_card(&app, &snapshot, rank); }
            return;
        }
        photo(snapshot, rank)
    });
    let (aw, roll, click) = (app.as_weak(), roll.clone(), open.clone());
    // The press until its release: the photo tile's or calendar card's stable identity under it (`None`: no tile), and
    // whether it was plain.
    let pressed: Pressed = Rc::new(Cell::new(None));
    let (aw_c, roll_c, pressed_c) = (app.as_weak(), roll.clone(), pressed.clone());
    app.on_roll_tile_choose(move |x, y, ctrl, shift| {
        let Some(app) = aw_c.upgrade() else { return };
        let at = roll_c.try_borrow().ok().and_then(|view| view.tile_at(&app, f64::from(x), f64::from(y)));
        let Some((snapshot, item)) = at else { return };
        let identity = hit_identity(&snapshot, item);
        if identity.is_none() || pressed_c.get().map(|(on, _)| on) != Some(identity) { return; }
        if let Ok(mut view) = roll_c.try_borrow_mut() { view.choose_at(&app, &snapshot, item, ctrl, shift); }
    });
    app.on_roll_tile_pointer(move |down, x, y, plain| {
        let Some(app) = aw.upgrade() else { return };
        let at = roll.try_borrow().ok().and_then(|view| view.tile_at(&app, f64::from(x), f64::from(y)));
        let identity = at.as_ref().and_then(|(snapshot, item)| hit_identity(snapshot, *item));
        if down {
            pressed.set(Some((identity, plain)));
            return;
        }
        let Some((went_down_on, plain_down)) = pressed.take() else { return };
        if !(plain && plain_down) { return; }
        if went_down_on.is_none() && identity.is_none() {
            // The roll's empty space (inside the element, where no tile is): the selection ends. The roll's own gesture,
            // so it asks as the roll even with the Review panel open (nothing on Months and Years: no tiles there).
            let inside = (0.0..app.get_roll_view_w()).contains(&x) && (0.0..app.get_roll_view_h()).contains(&y);
            if inside { if let Ok(mut view) = roll.try_borrow_mut() { view.choose_none_for(&app, crate::roll_view::choice::Asker::Roll); } }
            return;
        }
        let Some((snapshot, item)) = at.filter(|_| went_down_on.is_some() && went_down_on == identity) else { return };
        let Some(photo) = snapshot.photo_for_item(item) else { return };
        let rank = snapshot.order.ranks[&photo];
        click(snapshot, rank);
    });
    open
}

/// The landing accepted a Library landing with this ticket (`folder_opening.rs`, its ONE call, right after the
/// engine's `accepted`): when a click asked for it and the Library is still shown, the photo view is shown, and what
/// that open carries waits for the end of this landing ([`at_landing`]). A click's landing that does not switch drops
/// it.
pub(crate) fn landed(app: &slint::Weak<MainWindow>, ticket: Ticket) {
    if ticket.moving || !ASKED.with(|a| a.replace(false)) {
        return;
    }
    let ask = PENDING.with(Cell::take);
    // The explicit open is finished. Its installed engine session owns any remaining arrivals.
    let target = FIRST.with(|f| f.borrow_mut().take_if(|first| first.opened));
    let Some(app) = app.upgrade() else { return };
    if let Some(first) = target {
        if let Some(StayTarget::History { landed, .. }) = first.stay.map(|s| s.target) { landed(); }
        if let TargetOrder::Resolved((method, desc), journal) = first.order {
            if first.source == ListSource::BehindLibrary { end_above(&app); }
            app.set_sort_method(method.as_i32());
            app.set_sort_desc(desc);
            app.set_roll_folder_sort_method(method.as_i32());
            app.set_roll_folder_sort_desc(desc);
            app.set_roll_root_has_journal(journal);
        }
    }
    if app.get_library_mounted() {
        app.invoke_show_photo_view();
        ARMED.with(|a| a.set(ask));
    }
}

/// THE END OF A LIBRARY LANDING (`folder_opening.rs`, its ONE call, after every reset of the landing: a fresh list has
/// closed Compare and is at Fit): what the click's landing took ([`landed`]), on the landed list (`keys`: its photos in
/// its order, the engine's keys; `generation`: the list's generation). Nothing when its photo is not in that list.
/// - A Compare row's pair: the other photo goes to the other half, then the pressed photo to its half, each through the
///   photo view's own row (`sel-to-compare`): Compare on, the pressed photo in its half and focused, both halves
///   pinned, as two sends there leave them. Sent only once both positions are known.
/// - A row of the view of one photo: the photo view's own row (`view_rows::act`) on the landed photo, once. Compare A|B
///   switches the photo view's Compare on by its own rule (the landed photo A, the next B, or the one before at the
///   end), never off. Zoom 1:1 measures the photo's first picture (`photo-ready`), which comes after the landing: it
///   waits for it ([`photo_shown`]). Each other row is the photo view's own row (`view_rows::act`),
///   so a dialog up at the landing stops it where that row checks for one, as it would in the photo view.
pub(crate) fn at_landing(app: &MainWindow, keys: &[PhotoKey], generation: u64) {
    let Some(ask) = ARMED.with(Cell::take) else { return };
    let at = |key| keys.iter().position(|k| *k == key);
    match ask {
        LandingAsk::Compare(ask) => {
            if let (Some(pressed), Some(other)) = (at(ask.pressed), at(ask.other)) {
                app.invoke_sel_to_compare(other as i32, 1 - ask.half);
                app.invoke_sel_to_compare(pressed as i32, ask.half);
            }
        }
        LandingAsk::Row { photo, row } => {
            let Some(place) = at(photo) else { return };
            match row {
                ViewRow::ZoomOne => ZOOM_WAIT.with(|w| w.set(Some((generation, place)))),
                ViewRow::Compare if app.get_compare() => {}
                row => view_rows::act(app, row, place as i32),
            }
        }
    }
}

/// THE PHOTO VIEW HAS DRAWN THIS TICK (`frame_control.rs`, right after the display step: `current` the photo shown,
/// `generation` its list's): a Zoom 1:1 a press in the Library asked for ([`at_landing`]) is done once its landed photo
/// shows its first picture (`photo-ready`: the first one that can be shown, which can be a quick one before the full
/// detail), as the row does in the photo view. It is dropped, undone, when the Library is shown again, another list or
/// another photo is shown, the zoom handlers carry out a zoom of the person's own ([`own_zoom`]; a zoom they refuse
/// because the picture has not arrived leaves it waiting; a zoom away from Fit is also read here), Compare is on, or the
/// photo cannot be shown. While the zoom rows' gate is shut (`inspection-blocked`: a dialog, or a layer such as Settings) it waits,
/// and is done once that has closed, if it was not dropped meanwhile (the main session's decision, 8 December 2026).
pub(crate) fn photo_shown(app: &MainWindow, current: usize, generation: u64) {
    let Some((list, place)) = ZOOM_WAIT.with(Cell::get) else { return };
    let gone = app.get_library_mounted() || list != generation || place != current || app.get_compare()
        || !app.get_at_fit() || app.get_cur_failed() || app.get_cur_unsupported();
    if gone {
        ZOOM_WAIT.with(|w| w.set(None));
        return;
    }
    if app.get_inspection_blocked() {
        return;
    }
    if app.get_photo_ready() {
        ZOOM_WAIT.with(|w| w.set(None));
        view_rows::act(app, ViewRow::ZoomOne, -1);
    }
}

/// THE PERSON ZOOMS THE PHOTO VIEW THEMSELVES AND FALCON CARRIES IT OUT (`inspection.rs`; the owner, 13 December 2026,
/// answered "14A", choosing the way put to them as "Only a zoom that Falcon carries out cancels the 1:1 (Z and Zoom to
/// Fit always count, even when the photo is already fitted); a refused one changes nothing, and choosing Zoom 1:1 again
/// keeps it"): a wheel notch or a pinch that
/// changes the zoom, `zoom-at`; a click on the photo, a 1:1 chip or the Zoom 1:1 row that zooms to 1:1 or back to Fit,
/// `photo-clicked`; and Z and every Zoom to Fit row past the dialogs' gate, always, `pan-reset`. A Zoom 1:1 a press in
/// the Library asked for and still waiting ([`photo_shown`]) is dropped, as stepping to another photo drops it. A zoom
/// those handlers refuse because the picture has not arrived, and a notch the range swallows, do not come here, so the
/// 1:1 is still done once the picture shows. A Fit, and a zoom that ends back at Fit before the tick, leave nothing
/// [`photo_shown`] could read.
pub(crate) fn own_zoom() {
    ZOOM_WAIT.with(|w| w.set(None));
}

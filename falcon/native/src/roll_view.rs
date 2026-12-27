//! The Library's roll in the window: the interface thread's side (PLAN-B3 D1, D2, D3, D5; step 6, first part).
//!
//! The engine is `roll_model` (the walk, the order, the layout), `roll_layout` (the ONE place of cell arithmetic)
//! and, for the picture, `falcon_gpu::roll` with `roll_thumbs`. This module calls them and owns what a caller owns:
//!
//! - **When anything runs.** [`RollView::frame`] is called once a tick. While the window's `library-mounted` is
//!   false the roll keeps its picture and position while its folder remains open and Library stays enabled.
//!   An open Timeline photo also receives date reorders through the photo landing's tick.
//! - **The session.** Mounting starts a [`RollModel`] for the folder that is open (its whole tree); another open
//!   folder replaces it. Each frame installs at most `INSTALL_PER_FRAME` arrived folders and takes the newest
//!   snapshot.
//! - **The position, an `f64`** ([`Scroll`]). The window's `Flickable` scrolls inside a band of fixed height
//!   (`roll.slint`); the position is the band's base plus the place in the band, and the base moves when the place
//!   nears an end of the band. The scroll bar reads and seeks a fraction of the `f64` range.
//! - **The target** (`roll_stand`). Until the person moves the roll themselves it holds its target through every new
//!   snapshot: the top, the photo shown on entry, or the photo carried into a parent folder.
//! - **The anchor.** After the person moves the roll, a new snapshot keeps an anchor photo at its distance from the
//!   view's top. This is usually the first tile in view. Capture-ordered folders and Timeline prefer the visible
//!   outline, and deliberate switches and resizes can name their own anchor.
//! - **The slice headings** (`roll_headings`): placed in `render`, with the picture's own view; cleared with the session.
//! - **The current photo and the keys** (`roll_keys`): the outlined photo is kept in the session, followed at each frame
//!   and handed to the picture's drawing; a key moves it and the roll ([`RollView::key`]).
//! - **A walk that stops** is carried as a state (`roll-walk-state`, `roll-failed-folders`) with a log line, for the
//!   next part to draw: never shown as an empty roll.
//! - **A folder it cannot read** ([`root_unreadable`], the window's `roll-unreadable`): the roll's own folder was
//!   refused or did not answer (deleted, or its drive away), and the Library shows the folder with an x and "Couldn't
//!   read this folder" (roll.slint, `gone`) until a walk lists it again.
//!
//! - **The picture** ([`RollView::render`], called from Slint's `BeforeRendering`): the session's
//!   `roll_picture::Picture` draws the tiles of the rows in view (and of the rows under the title bar's band) for the
//!   position the scroller has at that moment, in the snapshot the tick last entered. The tick asks for a frame when
//!   the roll moved or something arrived, hands the dates and marks the thumbnail service read on to the model, and
//!   ends the picture with the session (every thumbnail request is cancelled there).
use crate::{
    roll_keys::{self, Current},
    roll_layout::{CellSize, RollLayout, Viewport},
    roll_picture::{Gear, Picture, UploadWork, View},
    roll_model::{Anchor, Cut, TimelineLevel, HelperExclusions, Progress, RollModel, RollSnapshot, INSTALL_PER_FRAME},
    tick::NotifEntry,
    roll_stand::{self, Target},
    ui::MainWindow,
};
use falcon_decode::walk::{DiskLister, WalkConfig, WalkLimits};
use slint::ComponentHandle;
use slint::wgpu_29::wgpu;
use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Instant,
};

/// From the title bar's lower edge to the first slice's heading's text: 6 px (the owner's pick "C" of 28 November 2026,
/// and to "the first heading's text box 6 px under the title bar's lower edge": "q1 a"). A roll with no headings keeps
/// its first row 18 px under the bar (`roll_layout.rs`, `BARE_TOP`).
pub(crate) const TOP_PAD: f64 = 6.0;
/// From the Library's bottom bar's top edge to the roll's lower edge, which is the window's: the bar's 46 px and the
/// 18 px under it (`LibraryBottomBar`, roll.slint). What of the roll a person sees ends at the bar's top edge.
pub(crate) const BAR_REACH: f64 = 64.0;
/// Arrived folders installed in one frame while the roll makes "Show all in photo view"'s list with the Library not
/// shown ([`RollView::prepare_unshown`]). An install is one path's interning, one buffer's adoption and one message, with
/// no row read (`RollModel::install_ready`); `INSTALL_PER_FRAME` paces them for a roll that draws each arrival. With
/// nothing drawn, the folders that decide the first photo come in sooner, and the photo view opens sooner.
pub(crate) const INSTALL_UNSHOWN: usize = 64;
/// After the last row: 82 px, so at the end of the scroll the last row stands 18 px above the Library's bottom bar.
pub(crate) const END_PAD: f64 = 18.0 + BAR_REACH;
/// The upper bar of a narrow window (roll.slint, `levelsarea`): its 46 px and the 8 px between it and the bar.
pub(crate) const LEVELS_REACH: f64 = 46.0 + 8.0;
fn picture_view(app: &MainWindow, pos: f64) -> View {
    View {
        pos,
        width: f64::from(app.get_roll_view_w()),
        height: f64::from(app.get_roll_view_h()),
        reach: f64::from(app.get_under_top()),
        scale: f64::from(app.window().scale_factor()),
    }
}

/// LB7 C: the soft top edge's flag from the shown roll's place (`scrolled`: the roll below its very top). The first
/// time after the Library is shown (`roll-edge-snap`) the edge takes it at once: the eased value is read while the
/// snap holds, so it stands at the flag with no fade, and from then on a change fades (main_window.slint, `roll-edge`).
pub(crate) fn edge_from_place(app: &MainWindow, scrolled: bool) {
    if app.get_roll_scrolled() != scrolled {
        app.set_roll_scrolled(scrolled);
    }
    if app.get_roll_edge_snap() {
        let _ = app.get_roll_edge_k();
        app.set_roll_edge_snap(false);
    }
}

/// The Library is not shown: its next frame with a roll sets the soft top edge at once ([`edge_from_place`]).
pub(crate) fn edge_parked(app: &MainWindow) {
    if !app.get_roll_edge_snap() {
        app.set_roll_edge_snap(true);
    }
}

/// The roll's room after its last row now (the main session for the owner, 30 November 2026: "the roll keeps that room
/// so that no photo is left under the bar at its end"): [`END_PAD`], and [`LEVELS_REACH`] more while the levels stand
/// in their bar above (the window's `roll-levels-above`), so the last row stands 18 px above the upper bar. Read in
/// every frame: when the room changes, the roll's position stays (only at the end does the end move).
pub(crate) fn end_pad(app: &MainWindow) -> f64 {
    END_PAD + if app.get_roll_levels_above() { LEVELS_REACH } else { 0.0 }
}
/// The scrolling band's height. Inside it a single-precision place keeps 1/128 px, so a 0.25 px touchpad step moves.
pub(crate) const BAND: f64 = 65_536.0;
/// The place in the band is brought back to the middle when it comes this near an end.
pub(crate) const BAND_EDGE: f64 = 8_192.0;

/// The roll's position: `base` (an `f64`, whole pixels) plus the scroller's place in its band.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Scroll {
    pub(crate) base: f64,
}
impl Scroll {
    /// The band's height for a roll `total` tall in a view `view` tall: the roll itself while it fits a band.
    pub(crate) fn band_h(total: f64, view: f64) -> f64 {
        if total <= BAND { total.max(view) } else { BAND }
    }
    /// The position for the scroller's `band_y` (the `Flickable`'s viewport-y: zero or negative).
    pub(crate) fn pos(&self, band_y: f32) -> f64 {
        self.base - f64::from(band_y)
    }
    /// Moves the base when the place nears an end of the band and the roll goes on there. Returns the scroller's
    /// new `band_y` for the SAME position, or `None` when nothing moved.
    pub(crate) fn rebase(&mut self, band_y: f32, total: f64, view: f64) -> Option<f32> {
        if total <= BAND {
            return (self.base != 0.0).then(|| self.place(self.pos(band_y), total, view));
        }
        let (off, last) = (-f64::from(band_y), BAND - view);
        let near_start = off < BAND_EDGE && self.base > 0.0;
        let near_end = off > last - BAND_EDGE && self.base < total - BAND;
        (near_start || near_end).then(|| self.place(self.base + off, total, view))
    }
    /// Puts the roll at `pos` (clamped to its range) with the place mid-band where the roll allows. Returns `band_y`.
    pub(crate) fn place(&mut self, pos: f64, total: f64, view: f64) -> f32 {
        let pos = pos.clamp(0.0, (total - view).max(0.0));
        self.base = if total <= BAND { 0.0 } else { (pos - (BAND - view) / 2.0).round().clamp(0.0, total - BAND) };
        -((pos - self.base) as f32)
    }
}

/// THE ROLL'S OWN FOLDER COULD NOT BE READ (GONELIB; the owner, 3 December 2026, message 786: "just put the words
/// there plus an icon: a folder with an x in it"), as the window's `roll-unreadable` carries it: the walk's top folder
/// (number 0) was refused or did not answer. A folder deleted on a drive that is there is refused by the system
/// (`NotFound`); a folder whose drive is away is refused by `roll_volumes::AvailableLister` the same way once the
/// drive's check has excluded it, so both read so. A folder with no photos is listed (`Complete`), never this; a folder
/// below the top that cannot be read is only counted (`failed_folders`).
pub(crate) fn root_unreadable(snapshot: &RollSnapshot) -> bool {
    use crate::library_record::FolderState;
    snapshot.folders.get(&0).is_some_and(|top| matches!(top.record.state, FolderState::Failed(_) | FolderState::NotAnswering))
}

/// What the roll's walk has come to, as the window's `roll-walk-state` carries it.
pub(crate) fn walk_state(p: Progress) -> i32 {
    match p {
        Progress::Walking | Progress::Cancelled => 0,
        Progress::Finished => 1,
        Progress::StoppedNotAnswering => 2,
    }
}

/// The folders of a snapshot that could not be read or stopped answering (cloud-only and passed folders are not
/// failures).
pub(crate) fn failed_folders(snapshot: &RollSnapshot) -> usize {
    snapshot.failed_folders
}

fn helper_notice(progress: Progress, counts: HelperExclusions, hide: bool, shown: bool) -> Option<String> {
    let HelperExclusions { folders, photos } = counts;
    if progress != Progress::Finished || hide || shown || (folders == 0 && photos == 0) {
        return None;
    }
    Some(match (folders, photos) {
        (0, _) => tr_plural!(photos,
            "Showing {n} system or hidden photo. To leave them out: Settings › Library",
            "Showing {n} system or hidden photos. To leave them out: Settings › Library"),
        (_, 0) => tr_plural!(folders,
            "Showing {n} helper or system folder. To leave them out: Settings › Library",
            "Showing {n} helper or system folders. To leave them out: Settings › Library"),
        (_, 1) => tr_plural!(folders,
            "Showing {n} helper or system folder ({photos} photo). To leave them out: Settings › Library",
            "Showing {n} helper or system folders ({photos} photo). To leave them out: Settings › Library", photos = photos),
        _ => tr_plural!(folders,
            "Showing {n} helper or system folder ({photos} photos). To leave them out: Settings › Library",
            "Showing {n} helper or system folders ({photos} photos). To leave them out: Settings › Library", photos = photos),
    })
}

fn helper_notice_entry(app: &MainWindow, progress: Progress, counts: HelperExclusions, hide: bool) -> Option<NotifEntry> {
    let words = helper_notice(progress, counts, hide, app.get_roll_helper_notice_shown())?;
    app.set_roll_helper_notice_shown(true);
    Some(NotifEntry::info(words, std::time::Instant::now()).with_open_settings())
}

/// The first tile in view and its distance from the view's top, in the roll's own coordinates (`pos` counts from
/// `TOP_PAD` above the layout).
fn anchor_at(snapshot: &RollSnapshot, pos: f64, view: f64) -> Option<Anchor> {
    snapshot.anchor(pos - TOP_PAD, view)
}
/// Keep a visible outline through calendar and folder capture-date reorders. Other Folder
/// scrolls hold the first tile. Explicit picks and resizes capture their own anchor.
fn scroll_anchor(snapshot: &RollSnapshot, pos: f64, view: f64, current: Current, held: Option<Anchor>) -> Option<Anchor> {
    if snapshot.cut == Cut::Folder && !snapshot.folder_order.uses_capture(snapshot.folder_sort.0) {
        return anchor_at(snapshot, pos, view);
    }
    let photo = if snapshot.cards() { held.map(|a| a.photo).or_else(|| current.photo(snapshot)) } else { current.photo(snapshot) };
    snapshot.anchor_for(pos - TOP_PAD, view - BAR_REACH, photo, None)
}
/// Where the roll must stand in `snapshot` for `anchor`'s photo to be where it was. `None`: the photo is gone.
fn pos_for(snapshot: &RollSnapshot, anchor: Anchor) -> Option<f64> {
    Some(snapshot.photo_rect(anchor.photo)?.y - anchor.offset + TOP_PAD)
}

thread_local! {
    /// The Folder | Timeline choice and Timeline's level asked for the roll that starts next, with its folder.
    static CUT_FOR: std::cell::RefCell<Option<(PathBuf, bool, i32)>> = const { std::cell::RefCell::new(None) };
}

/// Back or Forward to the Library on another folder (`folder_opening::wire_nav`) asks for that Library's Folder |
/// Timeline choice and level as they were: the roll shown now ends first (and its end puts the window's choice back to
/// Folder), so the choice waits for the roll that starts next. A matching empty landing applies it without a roll.
/// A roll that starts on a different folder drops it.
pub(crate) fn ask_cut_for(folder: PathBuf, timeline: bool, level: i32) {
    CUT_FOR.with(|c| *c.borrow_mut() = Some((folder, timeline, level)));
}

/// Apply the saved choice for a history return, at the roll's start or when the opened folder is genuinely empty.
pub(crate) fn apply_cut_for(app: &MainWindow, root: &Path) {
    if let Some((_, timeline, level)) = CUT_FOR.with(|c| c.borrow_mut().take()).filter(|(folder, ..)| folder == root) {
        app.set_roll_timeline(timeline);
        if timeline { app.set_roll_timeline_level(level); }
    }
}

/// Which folder the Library must show now (the one writer of this rule). `open` is the folder the photo view has
/// open (`None`: the app has no folder open), `library_list` whether the photo view's list is one the Library opened
/// (the opening engine's session is live for it), `roll` the folder of the roll there is, shown or parked, `above` the
/// folder a title bar folder menu's "Show in library view" showed the Library on, above the open one
/// (`roll_open::library_above`). While the list is the Library's the roll's folder stays, whatever folder the photo
/// view names (a photo opened from the Library lands with its own folder as the open one); with an ordinary list the
/// Library shows `above` while there is one, else it follows the photo view.
pub(crate) fn library_folder<'a>(open: Option<&'a Path>, library_list: bool, roll: Option<&'a Path>, above: Option<&'a Path>) -> Option<&'a Path> {
    match (open, roll) {
        (None, _) => None,
        (Some(_), Some(roll)) if library_list => Some(roll),
        (Some(_), _) if !library_list && above.is_some() => above,
        _ => open,
    }
}

type Start = Box<dyn Fn(PathBuf, Viewport, CellSize, &[PathBuf]) -> std::io::Result<RollModel>>;
type VolumeMonitor = Box<dyn Fn(&Path) -> std::io::Result<crate::roll_volumes::Monitor>>;
#[cfg(test)]
type TestStart = Box<dyn Fn(PathBuf, Viewport, CellSize) -> std::io::Result<RollModel>>;

#[path = "roll_hover.rs"]
mod hover;
#[cfg(any(target_os = "macos", test))]
#[path = "roll_menubar.rs"]
mod menu_bar;
#[cfg(any(target_os = "macos", test))]
pub(crate) use menu_bar::{menu_bar_command, menu_bar_target};
#[cfg(test)]
pub(crate) use menu_bar::{reading_awaited, wait_for_the_reading, walks};
#[path = "roll_marks.rs"]
mod marks;
pub(crate) use marks::{list_position, mark_key, mark_step, marks_for, photo_view_mark, photo_view_rate, photo_view_write, wire as wire_marks, Ask as MarkAsk};
#[path = "roll_turns.rs"]
mod turns;
pub(crate) use turns::{photo_view_turn, show_turn_values, turn_key, turn_of_action, wire_photo as wire_turns_photo, PhotoSide as TurnsPhotoSide};
#[path = "roll_date_progress.rs"]
mod dates;
#[path = "roll_choice.rs"]
pub(crate) mod choice;
#[path = "roll_menu.rs"]
mod menu;
#[path = "roll_view_rows.rs"]
mod view_rows;
#[path = "roll_select_new.rs"]
mod select_new;
#[cfg(test)]
pub(crate) use select_new::{answer_waits as select_new_answer_waits, awaited as select_new_awaited, judge as select_new_judge};
#[path = "roll_review.rs"]
mod review;
#[path = "roll_groups.rs"]
pub(crate) mod groups;
#[path = "roll_jump.rs"]
mod jump;
#[path = "roll_again.rs"]
mod again;
pub(crate) use review::wire as wire_review_panel;
pub(crate) use menu::{mark_rejected, wire as wire_menu};
pub(crate) use view_rows::wire as wire_view_rows;
pub(crate) use hover::wire as wire_hover;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnchorHold { None, Switch, Resize }

/// A place the person asked for, taken by the next frame as their own move (the target is dropped): a fraction of the
/// roll's range from the scroll bar, or the top of a slice's heading from a click on the floating heading
/// (`roll_headings::float_heading_top`) or on the bottom bar's Up button (`roll_headings::up_heading_top`), where the roll then stands as at its very top: at once, as the roll's other
/// moves (it has no animation of its own; only the wheel's scroll eases).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Seek { Fraction(f32), Heading(f64), Jump(i32) }

struct Session {
    watch: Option<crate::roll_thumbs::watch::Watch>,
    model: RollModel,
    root: Rc<Path>,
    revision: u64,
    width: Viewport,
    size: CellSize,
    /// Settings, LIBRARY, "Leave out helper folders and system files" as the model was last told (a model starts
    /// with everything in).
    hide: bool,
    anchor: Option<Anchor>,
    /// Cut sent to the worker, which may still be drawing up its first order.
    requested: Cut,
    folder_sort: crate::roll_model::PhotoSort,
    folder_order: crate::roll_model::FolderOrder,
    timeline_sort: crate::roll_model::PhotoSort,
    /// A switch or wheel resize keeps this photo and offset across publications until user movement.
    hold_anchor: AnchorHold,
    /// What the roll holds until the person moves it (`roll_stand`).
    target: Target,
    /// The target was set and the roll has not been put there yet (done at the next frame that has a snapshot).
    restand: bool,
    /// The photo with the outline (`roll_keys`).
    current: Current,
    /// Navigation in capture-ordered Folder since the last frame.
    outline_moved: bool,
    /// On Months and Years, the photo the arrow keys (or Home and End) last put the outline on, so its card is the one
    /// the person outlined: Compare A|B opens that card's first photo (`roll_view_rows.rs`). It counts only while the
    /// outline is still there (`current` names it) and the roll still shows cards.
    keyed_card: Option<crate::head_service::PhotoKey>,
    /// The chosen photos (`roll_choice.rs`): kept while the roll is parked, ended with the session.
    choice: choice::Choice,
    /// The scroller's place as the last frame left it: another value is the person's own move (a wheel step).
    band_y: f32,
    window_y: f32,
    said: (i32, usize),
    /// The snapshot the tick last entered (its anchor kept): the one the picture is drawn from.
    shown: Option<Arc<RollSnapshot>>,
    dates: dates::Dates,
    picture: Option<Picture>,
    /// The picture's worker could not start (said in the log): the roll stays without its picture.
    no_picture: bool,
    counted_scope: Option<u64>,
    review_watch_live: bool,
    /// A Timeline order was asked for in this session, so the order worker holds prepared covers (it keeps them
    /// while the roll shows Folder again). Before that it holds none, and a mark made in the photo view is no news
    /// for it.
    timeline_asked: bool,
    /// Marks made in the photo view on one folder since the last tick, for the order worker (R61 A5): the model's
    /// folder, the row in its record, the marks byte. Told once a folder at the next tick ([`Session::tell_marks`]).
    photo_marks: Vec<(u32, u32, u8)>,
    /// The frost-sized copies of the tiles' pictures the old frost took over the Library ([`RollView::frost_behind`]),
    /// kept while each picture is its tile's; dropped with the session.
    frost: crate::window_glass::OwnMips,
    /// A group just expanded or combined: its heading keeps its place on screen in the first snapshot cut that way
    /// (`roll_groups`). Dropped by the person's own scroll.
    group_hold: Option<groups::GroupHold>,
    /// A fresh walk of the roll's folder (`roll_again.rs`): the outlined photo and the choice it still has to find.
    again: again::Pending,
    /// A take-in the walk could not finish. Consumed by the export step for this session.
    take_in_restart: bool,
}

fn window_folder_sort(app: &MainWindow) -> crate::roll_model::PhotoSort {
    (crate::support::SortMethod::from_i32(app.get_roll_folder_sort_method()), app.get_roll_folder_sort_desc())
}

impl Session {
    fn manual_scroll(&mut self) {
        self.abandon_empty_return();
        self.hold_anchor = AnchorHold::None;
        self.target = Target::Free;
        self.group_hold = None;
    }
    /// Both views consume the same bounded handover. Receiving it releases the
    /// picture worker to offer its next batch, even while its drawing is parked.
    fn accept_facts(&mut self) {
        if let Some(u) = self.picture.as_mut().and_then(Picture::facts) {
            if let Some(work) = u.date_work { self.dates.accept(work, std::time::Instant::now()); }
            self.model.dates(u.dates);
            self.model.placements(u.placements);
            for page in u.review_pages { self.model.review_page(page); }
        }
    }
    /// The Library's order settings as the window holds them, told to the model where they changed (a pick may arrive
    /// before the first tick has made a model), then up to `install` arrived folders.
    fn follow_order(&mut self, app: &MainWindow, install: usize, folder_sort: crate::roll_model::PhotoSort) {
        let asked = RollView::asked_cut(app);
        if asked != self.requested {
            self.ask_cut(asked);
        }
        let folder_order = crate::counter_order::folder_order(app);
        if folder_order != self.folder_order {
            self.folder_order = folder_order;
            self.model.folder_order(folder_order);
        }
        if folder_sort != self.folder_sort {
            self.folder_sort = folder_sort;
            self.model.folder_sort(folder_sort);
        }
        let timeline_sort = (crate::support::SortMethod::from_i32(app.get_roll_timeline_sort_method()), app.get_roll_timeline_sort_desc());
        if timeline_sort != self.timeline_sort {
            self.timeline_sort = timeline_sort;
            self.model.timeline_sort(timeline_sort);
        }
        self.model.install_ready(install);
        self.take_in_restart |= self.model.take_in_needs_restart();
    }
    /// The Settings option: the model leaves helper folders, system files and hidden files out of the order, or takes
    /// them back, when the value changes (also right after a session's start, when it is already on). The value now.
    fn follow_hide(&mut self, app: &MainWindow) -> bool {
        let hide = app.get_roll_hide_helpers();
        if hide != self.hide {
            self.hide = hide;
            self.model.filter(hide);
        }
        hide
    }
    /// The cut asked of the order worker.
    fn ask_cut(&mut self, cut: Cut) {
        self.requested = cut;
        self.timeline_asked |= cut != Cut::Folder;
        self.model.cut(cut);
    }
    /// R61 A5: the photo view's marks since the last tick go to the order worker, once a folder (a group marked in
    /// the photo view is one message, and the worker builds one snapshot for it): its prepared Timeline covers are
    /// worked out again for the months and years those photos are in, as after a mark made in the Library
    /// (`RollView::marked`). The marks byte itself was written when the mark was made.
    fn tell_marks(&mut self) {
        let mut folders: Vec<(u32, Vec<(u32, u8)>)> = Vec::new();
        for (ix, row, marks) in self.photo_marks.drain(..) {
            match folders.iter_mut().find(|(f, _)| *f == ix) {
                Some((_, rows)) => rows.push((row, marks)),
                None => folders.push((ix, vec![(row, marks)])),
            }
        }
        for (ix, rows) in folders {
            #[cfg(test)]
            REVIEW_NOTES.with(|n| n.set(n.get() + 1));
            self.model.marks(ix, rows);
        }
    }
}

/// The existing Review row builder asks by owner and name. Resolve that request in the
/// same shown index as the roll tile without retaining another table of turn values.
#[derive(Default)]
struct PanelTurns {
    shown: std::sync::Weak<RollSnapshot>,
    owners: std::cell::RefCell<std::collections::HashMap<crate::identity::FolderIx, u32>>,
}

impl PanelTurns {
    #[expect(dead_code, reason = "no caller: the Review panel's rows over the Library read `ReviewRow.turns`, and the photo view on several folders draws from its own turn state, kept in step with the journal by `roll_turns.rs`")]
    fn is_empty(&self) -> bool {
        self.shown.upgrade().is_none_or(|s| s.review_list.len(crate::roll_model::ReviewFilter::Rotated, None) == 0)
    }

    #[expect(dead_code, reason = "no caller: the Review panel's rows over the Library read `ReviewRow.turns`, and the photo view on several folders draws from its own turn state, kept in step with the journal by `roll_turns.rs`")]
    fn get(&self, (owner, name): &(crate::identity::FolderIx, String)) -> Option<&'static u8> {
        let shown = self.shown.upgrade()?;
        let mut owners = self.owners.borrow_mut();
        let node = owners.get(owner).and_then(|ix| shown.folders.get(ix)).filter(|n| n.record.folder == *owner);
        let node = match node {
            Some(node) => node,
            None => {
                // Rebuild the folder lookup only when a requested owner first enters the listing.
                owners.clear();
                owners.extend(shown.folders.values().map(|n| (n.record.folder, n.ix)));
                shown.folders.get(owners.get(owner)?)?
            }
        };
        let row = node.record.named_row(name)?;
        let turn = shown.pending_turn(crate::head_service::PhotoKey { folder: node.ix, row })?;
        [0, 1, 2, 3].get(usize::from(turn))
    }
}

/// A different folder asked for while the Library is on screen. It has a walk, but no
/// tiles or pointer surface. The visible session stays in place until the photo lands.
struct BehindLibrary {
    session: Session,
    monitor: Option<crate::roll_volumes::Monitor>,
}

pub(crate) struct RollView {
    behind: Option<Box<BehindLibrary>>,
    kept_new_marks: Option<(Rc<Path>, crate::roll_model::arrivals::NewMarks)>,
    panel_open: Rc<crate::roll_panel::OpenHover>,
    turns: PanelTurns,
    // A photo-view turn or clear can precede the Library walk and its first folder record.
    early_review_turns: std::collections::HashMap<crate::identity::FolderIx, std::collections::HashMap<String, u8>>,
    hover: hover::Hover,
    start: Start,
    monitor_factory: Option<VolumeMonitor>,
    monitor: Option<crate::roll_volumes::Monitor>,
    volume_refresh: bool,
    notice_requests: Vec<crate::operation_notices::NoticeRequest>,
    session: Option<Session>,
    selection: Option<Rc<crate::one_selection::Selection>>,
    scroll: Scroll,
    /// Total viewports scrolled by the person, independent of anchor placement and band rebasing.
    scroll_travel: f64,
    pub(crate) sizes: Rc<crate::inspection::RollSize>,
    /// Bar, preview or heading destination, taken by the next frame.
    seek: Rc<Cell<Option<Seek>>>,
    jump: jump::Jump,
    /// The last frame did the roll's work with the Library mounted (the next such frame after a `false` is the entry).
    mounted: bool,
    /// A path click that contains the current photo, until the ordinary folder open lands.
    parent_crumb: Option<(PathBuf, roll_stand::Shown)>,
    #[cfg(windows)]
    return_held: bool,
    /// A front page card's pair, or the Folders panel's open row's on a folder the Library does not show, is opening its
    /// folder (`library_bridge::roll_held`): the Library shows no
    /// roll until that open lands, so none starts on the folder open before it.
    held: bool,
    /// "Show all in photo view" makes this roll's list while the Library is not shown (`library_bridge::frame_title`
    /// from `roll_open::unshown_folder`): each frame does the roll's model work with nothing drawn
    /// ([`RollView::prepare_unshown`]), and the newest list is [`RollView::list`].
    unshown: bool,
    /// The newest snapshot of the asked order made while [`RollView::unshown`] (ended with the session).
    unshown_list: Option<Arc<RollSnapshot>>,
    /// Current photo identity for standing on entry and shedding the parked view's farthest copies.
    photo: Option<Box<dyn Fn() -> Option<roll_stand::Shown>>>,
    before_allocation: Option<Box<dyn Fn(u64, u64)>>,
    /// What the picture is made with (`None`: a view with no picture, as some rows use).
    gear: Option<Gear>,
    /// Recorded batches the upload thread's queue could not take back at once; offered again each tick.
    returns: Vec<UploadWork>,
    tile_diagnostics: crate::roll_picture::diagnostics::Diagnostics,
    /// The resize callback can precede the tick that delivers a completed walk's notice.
    render_notice: Option<NotifEntry>,
    /// Sessions ended (left, replaced): the session's identity while one is live ([`RollView::session_identity`]), and
    /// for the rows that count.
    pub(crate) cancelled: usize,
    /// The window's Ctrl and Shift previews as the last tick saw them (a change asks for a frame: the bands).
    previews: (bool, bool),
    /// The Review panel over the Library: its list and the window of its rows (`roll_review.rs`).
    review: review::Review,
    /// What a fresh walk of the roll's folder carries to its new session (`roll_again.rs`).
    again: Option<again::Again>,
}

thread_local! {
    /// How many frames did the roll's work (a counting row: none while the Library is not mounted).
    pub(crate) static FRAMES: Cell<usize> = const { Cell::new(0) };
    /// Photos and slices the interface thread touched in the roll's frames (a counting row: bounded by the view).
    pub(crate) static FRAME_WORK: Cell<usize> = const { Cell::new(0) };
    /// How many times the order worker was told of marks made in the photo view on one folder (a counting row: once
    /// a folder for a batch).
    #[cfg(test)]
    pub(crate) static REVIEW_NOTES: Cell<usize> = const { Cell::new(0) };
    #[cfg(test)]
    static WALKS_AGAIN: Cell<usize> = const { Cell::new(0) };
}

/// The walk as the app runs it: the real lister, Falcon's own folder names and its export manifest.
pub(crate) fn app_walk_config() -> WalkConfig {
    WalkConfig {
        limits: WalkLimits::default(),
        platform: falcon_decode::dir_class::Platform::HERE,
        home: dirs_home(),
        own_names: vec![
            crate::support::PICKS_SUBFOLDER.into(),
            "Rejected".into(), // the app's one spelling of that folder (its call sites use the literal)
        ],
        export_manifest: crate::support::EXPORT_MANIFEST_FILE.into(),
    }
}
/// The person's home folder, the app's one way of knowing it (the Library's walk; "Go to folder"'s "~/" on a Mac).
pub(crate) fn dirs_home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

impl RollView {
    /// The explicit photo opening's existing pre-worker boundary.
    pub(crate) fn wire_panel_open(&self, open: &mut crate::library_open::OpenSession, scan: Rc<dyn Fn()>) {
        self.panel_open.wire(open, scan);
    }
    /// Supply the one bound photo after the reference panel's rest delay. None withdraws
    /// the hover; its retained tile window has an independent lifetime.
    #[cfg_attr(not(test), expect(dead_code, reason = "The Library Review interface consumes this backend entry."))]
    pub(crate) fn panel_hover(&mut self, row: Option<&crate::roll_model::ReviewRow>, px: [u32; 2])
        -> crate::roll_panel::PanelImage {
        if let (Some(s), Some(gear)) = (self.session.as_mut().filter(|_| self.mounted), &self.gear) {
            if let (Some(shown), Some(picture)) = (&s.shown, &mut s.picture) {
                return picture.panel_hover(&self.panel_open, shown, row, px, (gear.colour)());
            }
        }
        crate::roll_panel::PanelImage::Pending
    }
    #[cfg_attr(not(test), expect(dead_code, reason = "Read with panel_hover by the Library Review interface."))]
    pub(crate) fn panel_hover_loading(&self) -> bool {
        self.picture().is_some_and(Picture::panel_hover_loading)
    }
    /// Retained display pixels and their window-device geometry for the roll currently on
    /// screen. The consumer supplies the window position of the roll texture's top-left.
    /// Read by [`RollView::frost_behind`] (the old frost over the Library).
    pub(crate) fn visible_pixels(&self, origin: [f32; 2]) -> Vec<crate::roll_picture::VisiblePixels> {
        let Some(s) = self.session.as_ref().filter(|_| self.mounted) else { return Vec::new(); };
        match (&s.shown, &s.picture) {
            (Some(shown), Some(picture)) => picture.visible_pixels(shown, origin),
            _ => Vec::new(),
        }
    }
    /// WHAT THE ROLL DRAWS BEHIND A SURFACE OF THE OLD FROST (legacy blur over the Library; `window_glass::fill_behind`
    /// asks only while such a surface shows), for `window_glass::backdrop_layers`, in the frost's frame (the window's app px less
    /// `content-top`): the Library's ground (this element, the stage's colour, as `roll.slint` paints it) and each tile of
    /// the picture that crosses `region` (a menu's crop, `window_glass::frost_region`; `None`: the whole picture), in draw order.
    /// A tile's place is the one `Picture::draw_rims` gives it at the roll's place (the layout's rows in the picture,
    /// `snapped_cell` from the picture's top-left: at rest exactly the drawn cell), clipped to this element; its picture
    /// is the frost copy of the retained pixels the drawn picture shows there (`visible_pixels`; absent: not there yet),
    /// made once per picture and kept in the session while it is the tile's (`window_glass::OwnMips`). A card's cover covers its
    /// card, or its part of a year card (`year_card_parts`). Left out, as the photo view's frost leaves the like out: the
    /// headings and the cards' labels, the marks and badges, the outline and the rims, the hover overlay, the scroll bar
    /// and the bottom bar.
    pub(crate) fn frost_behind(&mut self, app: &MainWindow, region: Option<crate::backdrop::Rect>, behind: &mut crate::window_glass::Behind) {
        use crate::backdrop::Rect;
        behind.clear();
        if self.session.is_none() || !self.mounted {
            return;
        }
        let element = Rect::new(app.get_roll_view_x(), app.get_roll_view_y() - app.get_content_top(), app.get_roll_view_w(), app.get_roll_view_h());
        if !element.visible() {
            return;
        }
        if !app.get_ground_fade() {
            let c = app.global::<crate::ui::Theme>().get_stage();
            behind.ground = Some((element, [c.red(), c.green(), c.blue(), c.alpha()]));
        }
        let pixels: std::collections::HashMap<_, _> = self.visible_pixels([0., 0.]).into_iter().map(|v| (v.key, v.pixels)).collect();
        let (scale, reach) = (f64::from(app.window().scale_factor()), f64::from(app.get_under_top()));
        let top = self.scroll.pos(app.get_roll_band_y()) - TOP_PAD - reach;
        // The picture's top-left in the frost's frame, and the rows `draw_rims` takes, cut to the region's span.
        let (ox, oy) = (f64::from(element.x), f64::from(element.y) - reach);
        let mut span = top..top + reach + f64::from(element.h);
        if let Some(r) = region {
            span = span.start.max(top + f64::from(r.y) - oy)..span.end.min(top + f64::from(r.y + r.h) - oy);
        }
        let Some(s) = self.session.as_mut() else { return };
        let Some(shown) = s.shown.clone().filter(|_| span.start < span.end) else { return };
        let out = falcon_color::Gamut::from_i32(app.get_output_gamut());
        let place = |c: [f32; 4]| Rect::new((ox + f64::from(c[0]) / scale) as f32, (oy + f64::from(c[1]) / scale) as f32,
            (f64::from(c[2]) / scale) as f32, (f64::from(c[3]) / scale) as f32);
        let year = shown.cut == Cut::Timeline(TimelineLevel::Years);
        s.frost.begin();
        for rank in shown.layout.rows_in(span).into_iter().flat_map(|row| row.ranks) {
            let Some(r) = shown.layout.tile_rect(rank) else { continue };
            let cell = crate::roll_picture::snapped_cell(r, top, scale);
            let mut tile = |rect: Rect, clip: Rect, key: Option<crate::head_service::PhotoKey>, card: bool| {
                if region.is_some_and(|g| !rect.intersection(clip).intersection(g).visible()) {
                    return;
                }
                let picture = key.and_then(|k| pixels.get(&k)).and_then(|p| s.frost.mip(crate::window_glass::OwnPicture::Kept(p), out));
                behind.tiles.push(crate::window_glass::BehindTile { rect, clip, picture, card });
            };
            match shown.card_groups() {
                None => tile(place(cell), element, shown.order.photos.get(rank).copied(), false),
                Some(groups) => {
                    let group = &groups.groups[rank];
                    if year && !group.only_cloud {
                        let within = |p: [f32; 4]| place([cell[0] + p[0], cell[1] + p[1], p[2], p[3]]);
                        for (at, part) in falcon_gpu::roll::year_card_parts([cell[2], cell[3]], scale as f32).iter().enumerate() {
                            tile(within(part.photo), within(part.clip).intersection(element), group.covers.get(at).copied(), true);
                        }
                    } else {
                        tile(place(cell), element, group.covers.first().copied(), true);
                    }
                }
            }
        }
        s.frost.end();
    }
    /// The Review panel hands in its currently drawn, bound rows, centre first.
    /// Empty demand when hidden cancels its jobs independently of the roll's own view.
    #[cfg_attr(not(test), expect(dead_code, reason = "The Library Review interface consumes this backend entry."))]
    pub(crate) fn panel_thumbs(&mut self, rows: &[crate::roll_model::ReviewRow], px: [u32; 2])
        -> Vec<crate::roll_panel::PanelImage> {
        if let (Some(s), Some(gear)) = (self.session.as_mut().filter(|_| self.mounted), &self.gear) {
            if let (Some(shown), Some(picture)) = (&s.shown, &mut s.picture) {
                return picture.panel_thumbs(shown, rows, px, (gear.colour)());
            }
        }
        vec![crate::roll_panel::PanelImage::Pending; rows.len()]
    }
    /// The app's roll: the real lister over the open folder's tree.
    pub(crate) fn new(app: &MainWindow, gear: Gear) -> Self {
        Self::with_volumes(app, Box::new(|root, width, size, excluded| {
            let lister = crate::roll_volumes::AvailableLister { inner: Arc::new(DiskLister), excluded: excluded.to_vec() };
            RollModel::start_cached(Arc::new(lister), root, app_walk_config(), width, size)
        }), Some(gear), Some(Box::new(crate::roll_volumes::Monitor::new)))
    }
    /// With the model's start and the picture's gear injected (the rows: generated trees, listers and readers that
    /// count).
    #[cfg(test)]
    pub(crate) fn with(app: &MainWindow, start: TestStart, gear: Option<Gear>) -> Self {
        Self::with_volumes(app, Box::new(move |root, width, size, _| start(root, width, size)), gear, None)
    }

    fn with_volumes(app: &MainWindow, start: Start, gear: Option<Gear>, monitor_factory: Option<VolumeMonitor>) -> Self {
        let seek = Rc::new(Cell::new(None));
        let s = seek.clone();
        app.on_roll_seek(move |f| s.set(Some(Seek::Fraction(f))));
        let s = seek.clone();
        app.on_roll_jump(move |i| s.set(Some(Seek::Jump(i))));
        let s = seek.clone();
        app.on_roll_seek_top(move || s.set(Some(Seek::Heading(0.0))));
        // A click on the floating heading: its slice's own heading, where the picture on screen has it.
        let s = seek.clone();
        app.on_roll_float_click(move || {
            if let Some(y) = crate::roll_headings::float_heading_top() { s.set(Some(Seek::Heading(y))); }
        });
        // A click on the bottom bar's Up button: the same move, for the slice the roll's top is in.
        let s = seek.clone();
        app.on_roll_up_click(move || {
            if let Some(y) = crate::roll_headings::up_heading_top() { s.set(Some(Seek::Heading(y))); }
        });
        Self {
            #[cfg(windows)]
            return_held: false,
            behind: None, selection: None, parent_crumb: None,
            kept_new_marks: None, panel_open: Default::default(), turns: Default::default(), early_review_turns: Default::default(), hover: hover::Hover::default(), start, monitor_factory, monitor: None, volume_refresh: false, notice_requests: Vec::new(), session: None, scroll: Scroll::default(), scroll_travel: 0.0, sizes: Rc::default(), seek, jump: Default::default(), mounted: false, held: false, unshown: false, unshown_list: None, photo: None, before_allocation: None, gear, returns: Vec::new(), tile_diagnostics: Default::default(), render_notice: None, cancelled: 0, previews: (false, false), review: Default::default(), again: None,
        }
    }

    pub(crate) fn bind_selection(&mut self, selection: Rc<crate::one_selection::Selection>) {
        self.selection = Some(selection.clone());
        if let Some(s) = self.session.as_mut() {
            s.choice = choice::Choice::connected(Some(selection));
        }
    }

    pub(crate) fn forget_selected<'a>(&self, photos: impl Iterator<Item = (crate::identity::FolderIx, &'a str)>) {
        let mut photos = photos.peekable();
        if let Some(selection) = self.selection.as_ref().filter(|_| photos.peek().is_some()) {
            selection.edit(|chosen| for (folder, name) in photos { chosen.remove(folder, name); });
        }
    }
    /// EVERY MARK MADE IN THE PHOTO VIEW ON ONE FOLDER REACHES THE ROLL HERE (the store's one observer: the key, the
    /// corner pill, the star card, the photo menu, a tile of the grid or the Review panel, a group, Undo and Redo all
    /// write through `ReviewCommands`, which tells it of each photo that changed): the folder record's marks byte, the
    /// opening engine's revised marks, the picture's one instance, and a note for the order worker, which holds the
    /// Timeline's prepared covers (R61 A5: a cover rejected, flagged or starred in the photo view is worked out again;
    /// the note is told at the next tick, `Session::tell_marks`, also while the roll is parked). The photo view on a
    /// list of several folders does not come here (its marks go through the manager and `RollView::marked`).
    pub(crate) fn wire_review(roll: &Rc<std::cell::RefCell<Self>>, store: &crate::review_store::ReviewStore,
        shots: Arc<std::sync::Mutex<crate::identity::LiveList>>) {
        let roll = Rc::downgrade(roll);
        store.on_change(move |folder, place, review| {
            let Some(roll) = roll.upgrade() else { return };
            let mut roll = roll.borrow_mut();
            let Some(s) = &mut roll.session else { return };
            let Some((ix, record)) = s.model.review_folder(folder) else { return };
            let list = shots.lock().unwrap_or_else(|e| e.into_inner());
            let Some(shot) = list.get(place) else { return };
            let marks = review.rating.clamp(0, 5) as u8
                | if review.mark & crate::MARK_FLAG != 0 { 8 } else { 0 }
                | if review.mark & crate::MARK_REJECT != 0 { 16 } else { 0 };
            if let Some(open) = crate::library_open::session() {
                open.borrow().edit_revised_marks(ix,record,&shot.name,marks);
            }
            if let Some(row) = record.edit_marks(&shot.name, marks) {
                s.model.local_review(&mut s.shown, ix, record.listing_read, crate::roll_model::REVIEW_MARKS, vec![(row, marks)]);
                if let (Some(picture), Some(snapshot)) = (&mut s.picture, &s.shown) {
                    picture.edit_marks(snapshot, crate::head_service::PhotoKey { folder: ix, row }, marks);
                }
                if s.timeline_asked {
                    s.photo_marks.push((ix, row, marks));
                }
            }
        });
    }

    /// On foreground return without a live watcher, validate local review stamps on the drive worker.
    pub(crate) fn check_review_counts(&self) {
        if let Some(s) = self.session.as_ref().filter(|s| !s.review_watch_live) {
            if let (Some(p), Some(snapshot)) = (&s.picture, &s.shown) {
                p.refresh_reviews(snapshot, snapshot.included_folders.iter().copied().collect(), true);
            }
        }
    }

    pub(crate) fn changed_thumbnail(&mut self, folder: crate::identity::FolderIx, name: &str, turns: Option<u8>) {
        let Some(s) = self.session.as_mut() else {
            if let Some(turn) = turns { self.early_review_turns.entry(folder).or_default().insert(name.to_owned(), turn); }
            return;
        };
        let Some((ix, record)) = s.model.review_folder(folder) else {
            if let Some(turn) = turns {
                s.model.early_turns([(folder, [(name.to_owned(), turn)].into())].into());
            }
            return;
        };
        if let Some(row) = record.named_row(name) {
            let listing = record.listing_read;
            if let Some(turn) = turns {
                s.model.local_review(&mut s.shown, ix, listing, crate::roll_model::REVIEW_TURNS, vec![(row, (turn & 3) << 5)]);
            }
            if let Some(picture) = s.picture.as_mut() {
                picture.invalidate(crate::head_service::PhotoKey { folder: ix, row }, turns.is_none());
            }
        }
    }
    /// Called on the UI thread before an actual Library allocation. The two counts are new
    /// bytes needed and current Library graphics bytes (including the still-live old arrays).
    pub(crate) fn before_graphics_allocation(&mut self, callback: Box<dyn Fn(u64, u64)>) {
        self.before_allocation = Some(callback);
    }

    /// Charged parked Library graphics allocations and retained thumbnail bytes.
    pub(crate) fn parked_bytes(&self) -> (u64, usize) {
        self.picture().map_or((0, 0), Picture::parked_bytes)
    }

    /// Last full page allocation needed when the returning visible tiles replace compact arrays.
    pub(crate) fn rebuild_bytes(&self) -> u64 { self.picture().map_or(0, |p| p.rebuild_pages) }

    pub(crate) fn release_parked(&mut self, app: &MainWindow, device: &wgpu::Device, queue: &wgpu::Queue,
        gpu_target: u64, ram_target: usize, spare: u64, requested: &[roll_stand::Shown]) {
        if app.get_library_mounted() { return; }
        let pos = self.pos(app);
        let Some(s) = &mut self.session else { return };
        let (Some(snapshot), Some(picture)) = (&s.shown, &mut s.picture) else { return };
        let (graphics, ram) = picture.parked_bytes();
        if graphics <= gpu_target && ram <= ram_target { return; }
        let current = self.photo.as_ref().and_then(|get| get()).and_then(|shown| shown.parked_key(snapshot));
        let anchor = current.and_then(|key| snapshot.order.ranks.get(&key).copied()).or_else(|| s.current.rank(snapshot)).unwrap_or(0);
        s.frost = Default::default(); // its mips pin the source RAM thumbnails
        if graphics > gpu_target {
            picture.release_pages(app, device, queue, snapshot, anchor, gpu_target, spare, &mut self.returns);
        }
        if ram > ram_target {
            let view = f64::from(app.get_roll_view_h());
            let returned = picture_view(app, pos).parked_position(snapshot, end_pad(app), current);
            let top = returned - TOP_PAD - f64::from(app.get_under_top());
            let rows = snapshot.layout.rows_in(top - view..returned - TOP_PAD + 2.0 * view);
            let screen = rows.first().zip(rows.last()).map_or(0..0, |(first, last)| first.ranks.start..last.ranks.end);
            let mut protected: Vec<_> = requested.iter().filter_map(|shown| shown.parked_key(snapshot)).chain(current).collect();
            protected.sort_unstable();
            protected.dedup();
            if let Ok(mut store) = picture.kept.try_lock() {
                let previous = store.bytes;
                store.expire(ram_target, snapshot, anchor, &s.choice, &protected, screen);
                if store.bytes < previous { picture.refresh_return(); }
            }
        }
        if graphics > gpu_target { self.prepare_return(app); }
    }

    #[cfg(windows)]
    pub(crate) fn hold_return_preparation(&mut self, held: bool) {
        if std::mem::replace(&mut self.return_held, held) == held { return; }
        if let Some(picture) = self.session.as_mut().and_then(|s| s.picture.as_mut()) {
            picture.hold_return_preparation(held);
        }
    }

    fn prepare_return(&mut self, app: &MainWindow) {
        #[cfg(windows)]
        if self.return_held { return; }
        let Some(s) = &mut self.session else { return };
        let (Some(snapshot), Some(picture), Some(gear)) = (&s.shown, &mut s.picture, &self.gear) else { return };
        if !picture.can_prepare_return() { return; }
        let photo = self.photo.as_ref().and_then(|get| get());
        let view = picture_view(app, self.scroll.pos(app.get_roll_band_y()));
        picture.prepare_return(snapshot, view, end_pad(app), photo, (gear.colour)(),
            crate::support::mode_from_settings(app.get_mode_in_effect()));
    }

    pub(crate) fn thumbnail_budget(&mut self, app: &MainWindow, room: usize) {
        if let Some(picture) = self.session.as_mut().and_then(|s| s.picture.as_mut()) {
            let mode = crate::support::mode_from_settings(app.get_mode_in_effect());
            picture.set_budget(crate::roll_thumbs::kept::budget(room, mode, app.get_custom_thumbs_mb()));
        }
    }
    pub(crate) fn cache_limits(&self, limits: crate::support::date_cache_placement::Limits) {
        if let Some(capture) = self.session.as_ref().and_then(|s| s.model.drive.as_ref()).and_then(|d| d.capture()) {
            capture.limits(limits);
        }
    }
    /// Source of the photo view's actual identity, for standing on entry and for distance during release.
    pub(crate) fn photo_shown(&mut self, photo: Box<dyn Fn() -> Option<roll_stand::Shown>>) {
        self.photo = Some(photo);
    }
    /// Capture before the ordinary open replaces the photo list. An outline takes precedence
    /// over the photo view. A click during the initial walk can precede the first outlined tile.
    pub(crate) fn opening_crumb(&mut self, path: &Path, photo: impl FnOnce() -> Option<crate::Shot>) {
        self.parent_crumb = None;
        let shot = match self.session.as_ref().filter(|_| self.mounted) {
            // A fresh roll at the top has no browsed photo to carry.
            Some(s) if s.current == Current::First => return,
            Some(s) if s.current != Current::Aimed => {
                let Some(snapshot) = s.shown.as_ref() else { return };
                let Some(key) = s.current.photo(snapshot) else { return };
                let node = &snapshot.folders[&key.folder];
                node.record.shot(&node.path, key.row as usize)
            }
            _ => {
                let Some(shot) = photo() else { return };
                shot
            }
        };
        let Some(folder) = crate::identity::primary_path(&shot).and_then(|p| p.parent()) else { return };
        // A combined Library can show the photo's own folder below the active root.
        // That name opens its enclosing folder just as a higher name opens a wider list.
        if folder.starts_with(path) && self.folder().as_deref() != Some(path) {
            let target = roll_stand::Shown::Within(folder.to_owned(), shot.name.clone(), roll_stand::Sources::of(&shot));
            self.parent_crumb = Some((path.to_owned(), target));
        }
    }

    /// Run after the roll gets first use of a landing. The same-folder scan
    /// can still be running even once the open resolver has finished.
    pub(crate) fn settle_crumb(&mut self, in_flight: bool, reopening: impl FnOnce() -> bool) {
        if self.parent_crumb.is_some() && !in_flight && !reopening() {
            self.parent_crumb = None;
        }
    }

    /// The session's picture, once a frame was drawn (the rows look at it).
    pub(crate) fn picture(&self) -> Option<&Picture> {
        self.session.as_ref()?.picture.as_ref()
    }

    pub(crate) fn take_notice_requests(&mut self) -> impl Iterator<Item = crate::operation_notices::NoticeRequest> + '_ {
        self.notice_requests.drain(..)
    }

    pub(crate) fn log_background_return(&self) {
        crate::roll_picture::diagnostics::log_background_return(self.picture());
    }

    pub(crate) fn thumbnail_diagnostics(&mut self, app: &MainWindow, now: Instant) {
        if !crate::support::diagnostic_logging_enabled() {
            self.tile_diagnostics.stop();
            return;
        }
        let front = app.get_library_mounted() && !app.window().is_minimized()
            && crate::background_memory::falcon_is_active() == Some(true);
        self.diagnose_tiles(app, now, front);
    }
    /// The cache bar's count while the Library is shown (`browse_limits::library_cache_meter`): the picture's count of
    /// its window above and below the screen ([`crate::roll_picture::Picture::cache_meter`]); `None` while the roll has
    /// no picture or the picture no window yet.
    pub(crate) fn cache_meter(&self) -> Option<crate::roll_picture::LibraryMeter> {
        self.session.as_ref()?.picture.as_ref()?.cache_meter()
    }
    /// The tile diagnostic's step on the roll as it stands at this tick: run after the roll's `frame` and before its
    /// draw (`render`), so the picture the person sees is the one drawn at the previous turn.
    pub(crate) fn diagnose_tiles(&mut self, app: &MainWindow, now: Instant, front: bool) {
        let Some(session) = &self.session else { return; };
        let Some(shown) = &session.shown else { return; };
        let reach = f64::from(app.get_under_top());
        let top = self.scroll.pos(app.get_roll_band_y()) - TOP_PAD - reach;
        let bottom = top + reach + f64::from(app.get_roll_view_h());
        self.tile_diagnostics.step(now, front, session.picture.as_ref(), shown, top..bottom);
    }
    /// Offers the upload thread the batches it could not take back before.
    fn give_back(&mut self) {
        let Some(gear) = &self.gear else { return };
        for work in std::mem::take(&mut self.returns) {
            if let Err(work) = (gear.upload)(work) {
                self.returns.push(work);
            }
        }
    }
    fn geometry(&self, app: &MainWindow) -> (Viewport, CellSize) {
        let viewport = crate::inspection::RollSize::viewport(app);
        (viewport, CellSize::from_width(f64::from(self.sizes.sync(app, viewport))))
    }
    /// Once a frame, in Slint's `BeforeRendering`, with the window's device (`None` before the renderer has one).
    /// First it hands the scroll bar's hole in the window's resize zone to the window backend (`roll_bar_hole.rs`;
    /// none while the Library is not shown). Without a session it is one check more and nothing else; with a parked
    /// one (the Library not mounted) one more.
    pub(crate) fn render(&mut self, app: &MainWindow, gpu: Option<(&wgpu::Device, &wgpu::Queue, &wgpu::Instance)>) {
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Roll);
        use slint::ComponentHandle;
        crate::roll_bar_hole::publish(app);
        let Some(session) = &self.session else { return; };
        if !app.get_library_mounted() {
            return; // parked: nothing is drawn, nothing is asked of the thumbnail service
        }
        // A native resize can request painting before the next application tick. Reflow and
        // restore its anchor before this draw, using the session the person already sees.
        let (viewport, target) = self.geometry(app);
        if viewport.width > 0. && (viewport != session.width || target != session.size) {
            let root = session.root.clone();
            if let Some(notice) = self.update_frame(app, Some(&root)) { self.render_notice = Some(notice); }
        }
        let (Some(s), Some(gear), Some((device, queue, instance))) = (self.session.as_mut(), self.gear.as_ref(), gpu) else { return };
        let Some(snapshot) = s.shown.clone().filter(|_| !s.no_picture) else { return };
        let changes = s.watch.as_ref().map(|watch| watch.drain()).unwrap_or_default();
        s.review_watch_live = changes.live;
        let reset = changes.all || changes.paths.iter().any(|(path, removes_name)|
            *removes_name && snapshot.folders.values().any(|n| n.path.starts_with(path)));
        if reset {
            if let Some(picture) = s.picture.take() { picture.end(&mut self.returns); }
            s.counted_scope = None;
        }
        if s.picture.is_none() {
            match Picture::new(device, s.model.drive.clone().unwrap_or_else(|| crate::read_scheduler::SessionDrive::new(s.root.to_path_buf())), gear) {
                Ok(p) => s.picture = Some(p),
                Err(e) => {
                    s.no_picture = true; // not tried again in this session
                    crate::support::log_event(&format!("library: the roll's thumbnail worker could not start: {e}"));
                    return;
                }
            }
        }
        let picture = s.picture.as_mut().unwrap();
        picture.validate_files = s.root.is_absolute() && !changes.live;
        let mut changed_reviews = std::collections::BTreeSet::new();
        for (path, _) in changes.paths {
            if let Some(parent) = path.parent() {
                if let Some((&folder, node)) = snapshot.folders.iter().find(|(_, n)| n.path.as_path() == parent) {
                    if path.file_name().is_some_and(|n| n == crate::support::SELECTION_FILE || n == crate::support::LEGACY_SELECTION_FILE) {
                        changed_reviews.insert(folder);
                    }
                    for row in node.record.pixel_rows(&path) {
                        picture.invalidate(crate::head_service::PhotoKey { folder, row }, true);
                    }
                }
            }
        }
        picture.refresh_reviews(&snapshot, changed_reviews.into_iter().collect(), false);
        let view = picture_view(app, self.scroll.pos(app.get_roll_band_y()));
        crate::roll_headings::place(app, &snapshot, &view); // the slice headings: on this picture's tiles, to the real pixel
        let current = s.current.photo(&snapshot);
        // Stage 5, choosing: the chosen photos (re-found in this snapshot, `Choice::sync`) and the window's previews.
        s.choice.sync(&snapshot);
        let rims = crate::roll_picture::Rims { choice: Some(&s.choice), ctrl: app.get_sel_ctrl_preview(), shift: app.get_sel_preview(), marks: Some(&s.model.new_marks) };
        s.picture.as_mut().expect("made above").draw_rims(app, device, queue, instance, &snapshot, view, current, self.hover.photo(app), (gear.colour)(), &mut self.returns, &rims, self.before_allocation.as_deref());
        if s.counted_scope != Some(snapshot.revision) {
            s.counted_scope = Some(snapshot.revision);
            s.picture.as_ref().expect("made above").count_scope(&snapshot);
        }
    }
    /// A key of the roll (`roll_keys::wire`), on the shown snapshot: the outline moves and the roll with it, just
    /// enough, as the person's own move (the target is dropped). Enter answers the tile to open (the click's path).
    pub(crate) fn key(&mut self, app: &MainWindow, key: roll_keys::Key) -> Option<(Arc<RollSnapshot>, usize)> {
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Roll);
        let snapshot = self.session.as_ref()?.shown.clone()?;
        // The Review panel's pin over the Library (`roll_review.rs`): the arrows, Home and End step through its list.
        if let Some(step) = self.review_key(app, &snapshot, key) {
            if let Some(rank) = step { self.moved_to(app, &snapshot, rank); }
            return None;
        }
        let s = self.session.as_mut()?;
        let rank = match roll_keys::press(&mut s.current, &snapshot, key) {
            roll_keys::Press::Moved(rank) => rank,
            roll_keys::Press::Open(rank) => return Some((snapshot, rank)),
            roll_keys::Press::Stays => return None,
        };
        if snapshot.cards() {
            s.keyed_card = s.current.photo(&snapshot);
        }
        self.moved_to(app, &snapshot, rank);
        None
    }
    /// After the outline went to `rank` (a key, a mark key whose tile was out of view, Undo of one photo's mark): the
    /// person's own move (the target is dropped), the counter, and the roll moved just enough to show the tile.
    fn moved_to(&mut self, app: &MainWindow, snapshot: &Arc<RollSnapshot>, rank: usize) {
        let (pos, view) = (self.pos(app), f64::from(app.get_roll_view_h()));
        self.parent_crumb = None;
        let Some(s) = self.session.as_mut() else { return };
        s.target = Target::Free;
        s.hold_anchor = AnchorHold::None;
        s.outline_moved = snapshot.cut == Cut::Folder && snapshot.folder_order.uses_capture(snapshot.folder_sort.0);
        Self::counter(app, snapshot, Some(rank));
        let end = end_pad(app);
        let total = TOP_PAD + snapshot.layout.height() + end;
        if let Some(to) = snapshot.photo_rect(snapshot.order.photos[rank]).and_then(|tile| roll_keys::just_enough(tile, pos, view, total, end)) {
            s.dates.moved(std::time::Instant::now());
            let y = self.scroll.place(to, total, view);
            app.set_roll_band_y(y);
            s.band_y = y;
            s.anchor = anchor_at(snapshot, self.scroll.pos(y), view);
        }
        if snapshot.cards() {
            s.anchor = snapshot.anchor_for(self.scroll.pos(app.get_roll_band_y()) - TOP_PAD,
                view - BAR_REACH, s.current.photo(snapshot), None);
        }
        self.hover_current(app, self.hover.photo(app)); // the current photo moved: onto the hovered tile or off it
        use slint::ComponentHandle;
        app.window().request_redraw();
    }
    pub(crate) fn pos(&self, app: &MainWindow) -> f64 {
        self.scroll.pos(app.get_roll_band_y())
    }

    pub(crate) fn scroll_travel(&self) -> f64 {
        self.scroll_travel
    }
    /// The tile at a point of the roll's element (px from its upper left corner) as the picture on screen has it: the
    /// shown snapshot and the tile's rank in it, by the layout's own `tile_at` at the roll's position. `None`: the
    /// point is outside the element, no tile is there, or nothing is shown yet. (`roll_open.rs`: the click.)
    pub(crate) fn tile_at(&self, app: &MainWindow, x: f64, y: f64) -> Option<(Arc<RollSnapshot>, usize)> {
        let snapshot = self.session.as_ref()?.shown.clone()?;
        if !(0.0..f64::from(app.get_roll_view_w())).contains(&x) || !(0.0..f64::from(app.get_roll_view_h())).contains(&y) {
            return None;
        }
        let rank = snapshot.layout.tile_at(x, self.pos(app) - TOP_PAD + y)?;
        Some((snapshot, rank))
    }
    /// The folder the roll is of (`None`: no roll).
    pub(crate) fn folder(&self) -> Option<Rc<Path>> {
        self.session.as_ref().map(|s| s.root.clone())
    }
    /// The roll's session as one number, unique per session: how many sessions ended before it (the same folder opened
    /// again is another session). The Review panel's list is made in it, and the Library's export holds a recount to
    /// the session of its press with it (`library_export.rs`). `None`: no roll.
    pub(crate) fn session_identity(&self) -> Option<usize> {
        self.session.as_ref().map(|_| self.cancelled)
    }
    /// Queue a listing on the current walk without ending the shown or parked session.
    pub(crate) fn take_in(&mut self, folders: &[PathBuf]) -> bool {
        self.session.as_ref().and_then(|s| s.shown.as_ref().map(|shown| s.model.take_in(shown, folders)))
            == Some(crate::roll_model::TakeIn::Taking)
    }
    pub(crate) fn window_returned(&self) {
        if let Some(s) = &self.session { s.model.window_returned(); }
    }

    /// The view supplies its previously displayed count, including across a root change.
    #[allow(dead_code)] // Interface entry for the pending-photo chip.
    pub(crate) fn pending_photos(&self, previous: usize) -> (usize, bool) {
        let count = self.session.as_ref().map_or(0, |s| s.model.pending_photos());
        (count, count != previous)
    }

    #[allow(dead_code)] // Explicit acceptance for the other policy choices.
    pub(crate) fn add_pending_photos(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.model.add_pending_photos())
    }

    /// Whether the shown snapshot's photo is marked NEW (the rows; the picture's blue glow reads the marks through
    /// `roll_new_glow.rs`, and a mark ends with its glow).
    #[cfg(test)]
    pub(crate) fn photo_is_new(&self, photo: crate::head_service::PhotoKey) -> bool {
        self.session.as_ref().is_some_and(|s| s.shown.as_ref().is_some_and(|shown| s.model.new_marks.contains(shown, photo)))
    }

    pub(crate) fn take_in_needs_restart(&mut self) -> bool {
        self.session.as_mut().is_some_and(|s| std::mem::take(&mut s.take_in_restart))
    }
    /// The rank of the photo with the outline in the shown roll (`None`: no roll shown, or no photo has the outline yet).
    /// The Library's export sheet samples it when no photo of its set is on this device (`library_export::sample_shot`).
    pub(crate) fn outlined_rank(&self) -> Option<usize> {
        let s = self.session.as_ref()?;
        s.current.rank(s.shown.as_ref()?)
    }
    /// Map a photo-cache resident into the displayed Library order without reading its file.
    pub(crate) fn cache_rank(&self, place: &crate::library_open::ReturnPoint,
        owner: crate::identity::FolderIx, shot: &crate::Shot) -> Option<usize> {
        let ix = self.session.as_ref()?.model.review_folder(owner)?.0;
        let node = place.snapshot.folders.get(&ix).filter(|n| n.record.folder == owner)?;
        let row = node.record.named_row(&shot.name)?;
        let listed = node.record.shot(&node.path, row as usize);
        if shot.jpg != listed.jpg || shot.raw != listed.raw { return None; }
        place.snapshot.order.ranks.get(&crate::head_service::PhotoKey { folder: ix, row }).copied()
    }

    /// The actual visible place in this Library order, even after scrolling far from the outline.
    pub(crate) fn visible_place(&self, app: &MainWindow) -> Option<crate::library_open::ReturnPoint> {
        let s = self.session.as_ref()?;
        let snapshot = s.shown.as_ref()?;
        let scroll = self.pos(app) - TOP_PAD;
        let height = f64::from(app.get_roll_view_h()) - BAR_REACH;
        let photo = snapshot.anchor_for(scroll, height, s.current.photo(snapshot), None)?.photo;
        let rank = *snapshot.order.ranks.get(&photo)?;
        Some(crate::library_open::ReturnPoint { snapshot: snapshot.clone(), photo, rank })
    }

    /// Use the outline, or the first visible tile while the roll waits for an outline.
    pub(crate) fn overview_rank(&self, app: &MainWindow) -> Option<usize> {
        self.outlined_rank().or_else(|| self.first_on_screen(app))
    }

    /// The first photo on screen, by its rank in the shown snapshot: the first photo of the topmost row in view (on
    /// Months and Years the first photo of the topmost card's month or year). `None`: no row is in view.
    pub(crate) fn first_on_screen(&self, app: &MainWindow) -> Option<usize> {
        let snapshot = self.session.as_ref()?.shown.as_ref()?;
        let top = self.pos(app) - TOP_PAD;
        let rows = snapshot.layout.rows_in(top..top + f64::from(app.get_roll_view_h()));
        let photos = snapshot.photo_range(rows.first()?.ranks.clone());
        (!photos.is_empty()).then_some(photos.start)
    }

    /// Move the outline and scroll its tile or calendar card through the key-navigation path.
    pub(crate) fn overview_move(&mut self, app: &MainWindow, rank: usize) {
        let Some(s) = self.session.as_mut() else { return };
        let Some(snapshot) = s.shown.clone() else { return };
        let Some(&photo) = snapshot.order.photos.get(rank) else { return };
        s.current = Current::Photo(photo);
        self.moved_to(app, &snapshot, rank);
    }

    /// The folder of the photo with the outline in the shown roll (`None`: no roll shown, or no photo has the outline
    /// yet). The title bar's row of folders names it (`title_row::tick`).
    pub(crate) fn outlined_folder(&self) -> Option<Arc<PathBuf>> {
        let s = self.session.as_ref()?;
        let snapshot = s.shown.as_ref()?;
        let key = s.current.photo(snapshot)?;
        snapshot.folders.get(&key.folder).map(|node| node.path.clone())
    }
    fn counter(app: &MainWindow, snapshot: &RollSnapshot, rank: Option<usize>) {
        app.set_roll_counter(crate::counter_order::facts(snapshot.merge_layer, snapshot.order.multiple_photo_folders,
            rank, snapshot.order.photos.len()));
    }

    fn asked_cut(app: &MainWindow) -> Cut {
        if !app.get_roll_timeline() { return Cut::Folder; }
        Cut::Timeline(match app.get_roll_timeline_level() {
            1 => TimelineLevel::Days,
            2 => TimelineLevel::Months,
            3 => TimelineLevel::Years,
            _ => TimelineLevel::AllPhotos,
        })
    }

    pub(crate) fn wire_timeline(app: &MainWindow, view: &Rc<std::cell::RefCell<Self>>) {
        app.set_roll_levels_ready(4);
        let (window, roll) = (app.as_weak(), view.clone());
        app.on_roll_pick_timeline(move |timeline| {
            let Some(app) = window.upgrade() else { return };
            if !app.get_library_mounted() || app.get_roll_timeline() == timeline { return; }
            app.set_roll_timeline(timeline);
            roll.borrow_mut().request_cut(&app);
        });
        let (window, roll) = (app.as_weak(), view.clone());
        app.on_roll_pick_level(move |level| {
            let Some(app) = window.upgrade() else { return };
            if !app.get_library_mounted() || !app.get_roll_timeline() || !(0..4).contains(&level)
                || app.get_roll_timeline_level() == level { return; }
            app.set_roll_timeline_level(level);
            roll.borrow_mut().request_cut(&app);
        });
    }

    fn request_cut(&mut self, app: &MainWindow) {
        self.hold_photo(app, None);
        if let Some(s) = self.session.as_mut() {
            s.ask_cut(Self::asked_cut(app));
            s.dates.publish(app, s.requested, s.shown.as_deref());
        }
        app.window().request_redraw();
    }

    /// Both a card click and Enter use the bar's level-pick path. The group's first photo
    /// in the displayed direction starts the lower level at the top, independently of its cover.
    pub(crate) fn drill_card(&mut self, app: &MainWindow, snapshot: &Arc<RollSnapshot>, rank: usize) -> bool {
        let next = match snapshot.cut {
            Cut::Timeline(TimelineLevel::Years) => 2,
            Cut::Timeline(TimelineLevel::Months) => 1,
            _ => return false,
        };
        if !app.get_library_mounted() { return true; }
        let Some(group) = snapshot.order.photos.get(rank).and_then(|&p| snapshot.group_for(p)) else { return true };
        let Some(photo) = snapshot.photo_for_item(group) else { return true };
        // The displayed card is the action's source, even while an earlier Folder
        // pick is waiting for publication. This newer action requests Timeline.
        app.set_roll_timeline(true);
        app.set_roll_timeline_level(next);
        self.request_cut(app);
        if let Some(s) = self.session.as_mut() {
            s.anchor = Some(Anchor { photo, offset: 0.0 });
            s.hold_anchor = AnchorHold::Switch;
            s.current = Current::Photo(photo);
            s.target = Target::Free;
        }
        true
    }

    /// Remember the photo in the picture actually on screen. A second switch without a scroll
    /// reuses the original offset even if the intermediate layout clamped it at an end.
    pub(crate) fn hold_photo(&mut self, app: &MainWindow, pointer: Option<(f64, f64)>) {
        let pos = self.pos(app);
        let Some(s) = &mut self.session else { return };
        let Some(shown) = &s.shown else { return };
        if pointer.is_none() && s.hold_anchor == AnchorHold::Switch && app.get_roll_band_y() == s.band_y { return; }
        let photo = if shown.cards() { s.anchor.map(|a| a.photo).or_else(|| s.current.photo(shown)) } else { s.current.photo(shown) };
        if let Some(anchor) = shown.anchor_for(pos - TOP_PAD, f64::from(app.get_roll_view_h()) - BAR_REACH,
            photo, pointer) {
            s.anchor = Some(anchor);
            s.hold_anchor = if pointer.is_some() { AnchorHold::Resize } else { AnchorHold::Switch };
            s.band_y = app.get_roll_band_y();
            s.target = Target::Free;
        }
    }

    fn hold_sort_anchor(&mut self, app: &MainWindow) {
        if app.get_library_mounted() {
            self.hold_photo(app, None);
            if let Some(s) = self.session.as_mut() {
                if let Current::Photo(photo) = s.current {
                    if s.anchor.is_none_or(|a| a.photo != photo) {
                        // The outline can be offscreen after a scroll. A deliberate sort brings
                        // that selection back using the same anchor as a calendar drill-down.
                        s.anchor = Some(Anchor { photo, offset: 0.0 });
                        s.hold_anchor = AnchorHold::Switch;
                        s.target = Target::Free;
                    }
                }
            }
        }
    }

    pub(crate) fn sort_folders(&mut self, app: &MainWindow, order: crate::roll_model::FolderOrder,
        share: bool) -> Option<crate::roll_model::SharedOrder> {
        self.hold_sort_anchor(app);
        let s = self.session.as_mut()?;
        s.folder_order = order;
        s.model.folder_order(order);
        app.window().request_redraw();
        share.then(|| s.model.share_order())
    }

    pub(crate) fn sort_photos(&mut self, app: &MainWindow, sort: crate::roll_model::PhotoSort,
        share: bool) -> Option<crate::roll_model::SharedOrder> {
        self.hold_sort_anchor(app);
        let s = self.session.as_mut()?;
        if app.get_date_sort_only() {
            s.timeline_sort = sort;
            s.model.timeline_sort(sort);
        } else {
            s.folder_sort = sort;
            s.model.folder_sort(sort);
        }
        app.window().request_redraw();
        share.then(|| s.model.share_order())
    }

    pub(crate) fn switch_order(&mut self, app: &MainWindow, layer: crate::roll_model::MergeLayer,
        share: bool) -> Option<crate::roll_model::SharedOrder> {
        let s = self.session.as_ref()?;
        s.model.merge_layer(layer);
        if app.get_library_mounted() {
            use slint::ComponentHandle;
            app.window().request_redraw();
        }
        share.then(|| s.model.share_order())
    }

    #[cfg(test)]
    pub(crate) fn snapshot(&mut self) -> Option<&Arc<RollSnapshot>> {
        self.session.as_mut()?.model.snapshot()
    }

    /// Read for a close (`library_rotations::close_count`), including over a parked roll. `None`: no roll session, so
    /// the Library has no part in the close (risk R4).
    pub(crate) fn close_rotations(&self) -> Option<crate::roll_model::CloseRotations> {
        self.session.as_ref().map(|session| session.model.close_rotations())
    }

    /// How many folders hold the turns [`RollView::close_rotations`] counts (`None`: no session or no current answer).
    pub(crate) fn close_rotation_folders(&self) -> Option<usize> {
        self.session.as_ref()?.model.close_rotation_folders()
    }

    /// The folders of the shown publication, for the Library's Apply and Discard to count over (`None`: nothing shown).
    pub(crate) fn file_scope(&self) -> Option<crate::roll_model::FileScope> {
        let session = self.session.as_ref()?;
        Some(session.model.file_scope(session.shown.as_ref()?))
    }

    /// The photos at `ranks` of the shown publication, pinned for a file action (the Library's export,
    /// `library_export.rs`): one pass over the shown order. `None`: nothing shown, or `ranks` are not all of it.
    pub(crate) fn file_selection_of(&self, ranks: &[usize]) -> Option<crate::roll_model::FileSelection> {
        let session = self.session.as_ref()?;
        let shown = session.shown.as_ref()?;
        let total = shown.order.photos.len();
        let mut wanted = vec![false; total];
        for &rank in ranks {
            *wanted.get_mut(rank)? = true;
        }
        let photos = shown.file_photos().enumerate().filter(|(rank, _)| wanted[*rank]).map(|(_, photo)| photo);
        Some(session.model.file_selection(shown, photos))
    }

    /// The Library's Apply rotations fades (`lib-rotations-wait`), as the photo view's fades while its folder waits: while
    /// the shown publication's count is not finished, or one of its folders waits for its review data to be read again
    /// or is still being listed. A folder whose review data cannot be read, or that the walk could not list, holds no
    /// counted turn and fades nothing.
    pub(crate) fn rotations_wait(&self) -> bool {
        use crate::library_record::FolderState;
        let Some(shown) = self.session.as_ref().and_then(|s| s.shown.as_ref()) else { return false };
        if shown.review_counts.state == crate::roll_model::CountState::Counting {
            return true;
        }
        let included = || shown.included_folders.iter().filter_map(|ix| shown.folders.get(ix));
        included().any(|n| matches!(n.record.state, FolderState::InProgress))
            || crate::support::review_data_unresolved_any(included().map(|n| n.path.as_path()))
    }

    /// Only the roll that supplies the open photo list may claim its walk, dates or stars.
    pub(crate) fn update_photo_waits(&self, app: &MainWindow) {
        let Some(s) = &self.session else { return };
        let mut waits = crate::roll_picture::PhotoWaits::default();
        if !app.get_library_mounted() {
            waits.parked = true;
            let first = crate::roll_open::waiting_for_first();
            waits.walk = first;
            if let Some(list) = s.model.current_snapshot() {
                let (joining, follows) = crate::library_open::session().map_or((false, false),
                    |engine| engine.borrow().roll_subscriptions(list));
                // Show all waits on more folders, and a photo list that follows this Library grows with its folder
                // search: the search goes on while the photo view shows (the owner, 3 December 2026, message 794).
                waits.walk |= joining || follows && (list.progress == Progress::Walking || list.cut != Cut::Folder
                    || list.folder_order.needs_photo_facts(list.folder_sort.0));
                waits.dates = (follows || first && crate::roll_open::staying()) && (list.reads_timeline_dates() && !list.date_progress.complete ||
                    list.cut == Cut::Folder && list.date_progress.unread != 0 &&
                    (list.folder_sort.0 == crate::support::SortMethod::Taken || list.folder_order.uses_capture(list.folder_sort.0)));
                waits.count = (first || follows) && list.cut == Cut::Folder && list.folder_sort.0 == crate::support::SortMethod::Rating;
            }
        }
        if let Some(picture) = &s.picture {
            picture.photo_waits(waits);
        } else if let Some(drive) = &s.model.drive {
            drive.set_library_parked(waits.parked, waits.walk);
        }
    }

    /// Whether a "Show all in photo view" waits for this roll's first photo (`roll_open::first_tick`), for its picture's
    /// worker (`Picture::await_first`).
    pub(crate) fn await_first(&self, waiting: bool) {
        let asked = self.behind.as_ref().map(|b| &b.session).or(self.session.as_ref());
        if let Some(picture) = asked.and_then(|s| s.picture.as_ref()) { picture.await_first(waiting); }
    }
    /// Whether the open Review panel (`panel_open`) waits on the shown publication's review count, the first clause of
    /// [`RollView::rotations_wait`], for its picture's worker (`Picture::await_count`).
    pub(crate) fn await_count(&self, panel_open: bool) {
        let Some(s) = self.session.as_ref() else { return };
        let counting = s.shown.as_ref().is_some_and(|shown| shown.review_counts.state == crate::roll_model::CountState::Counting);
        if let Some(picture) = s.picture.as_ref() { picture.await_count(panel_open && counting); }
    }

    /// A Show all subscription delivers its next publication with either view mounted. An ordinary
    /// list opened during discovery takes new folders from the parked Library. Orders that need
    /// dates or stars also take those facts. The mounted view owns drawing and scroll position.
    pub(crate) fn follow_parked_order(&mut self, app: &MainWindow,
        opening: &mut crate::library_open::OpenSession, photo: crate::head_service::PhotoKey) {
        if opening.joining() {
            opening.follow_join(photo);
            return;
        }
        if app.get_library_mounted() { return; }
        let Some(s) = self.session.as_mut() else { return };
        let needs_facts = self.unshown || s.requested != Cut::Folder || s.folder_order.needs_photo_facts(s.folder_sort.0);
        let current = s.model.current_snapshot();
        let follows_walk = current.is_some_and(|list| opening.follows_walk(list));
        if !needs_facts && !follows_walk { return; }
        let walking = current.is_some_and(|list| list.progress == Progress::Walking);
        if follows_walk && walking && !self.unshown {
            s.model.install_ready(INSTALL_PER_FRAME);
        }
        if needs_facts { s.accept_facts(); }
        // Retry handing off the final discovery result if the opening engine was busy.
        // Entry-based orders leave later model publications for the Library's return.
        let snapshot = if needs_facts || walking { s.model.snapshot() } else { s.model.current_snapshot() };
        if let Some(snapshot) = snapshot {
            if let Some(picture) = s.picture.as_mut().filter(|_| needs_facts) { picture.parked_order(snapshot); }
            opening.follow_order(snapshot, photo);
        }
    }
    pub(crate) fn leave(&mut self, app: &MainWindow) {
        self.end_session(app, false);
    }
    fn end_session(&mut self, app: &MainWindow, keep_order: bool) {
        self.again = None;
        self.monitor = None;
        self.volume_refresh = false;
        self.unshown_list = None;
        self.tile_diagnostics.stop();
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Roll);
        self.hover.clear(app);
        self.jump.clear(app);
        self.review_end(app); // the Review panel's list was this roll's
        self.retire_restore(app); // the Restore pill was about this roll
        if let Some(mut s) = self.session.take() {
            s.model.cancel();
            self.kept_new_marks = Some((s.root.clone(), s.model.new_marks.clone()));
            if let Some(p) = s.picture.take() {
                p.end(&mut self.returns); // the worker ends with it: every thumbnail request is cancelled
                app.set_roll_picture(slint::Image::default());
            }
            crate::roll_headings::clear(app);
            self.cancelled += 1;
            crate::support::log_event("library: the roll's session ended (walk cancelled)");
        }
        if !keep_order { app.set_roll_timeline(false); }
        app.set_roll_scrolled(false);
        app.set_roll_counter(Default::default());
        self.scroll = Scroll::default();
        self.seek.set(None);
        app.set_roll_band_y(0.0);
        app.set_roll_band_h(0.0);
        app.set_roll_bar_frac(0.0);
        app.set_roll_bar_vis(1.0);
        app.set_roll_walk_state(0);
        app.set_roll_failed_folders(0);
        app.set_roll_unreadable(false);
        app.set_roll_putting_dates_in_order(false);
        app.set_roll_date_progress_on(false);
        app.set_roll_date_progress_text(Default::default());
        app.set_roll_date_cloud_text(Default::default());
    }
    /// Once a tick. `open` is the folder the Library must show (`library_folder`'s answer; `None`: no folder).
    /// A new snapshot can return one entry for the notification log.
    ///
    /// While the Library is not mounted (the photo view is shown) a roll is PARKED: its session, its model, its
    /// picture and its position are kept, with no interface work or redraws for it. New Library reads and quiet listings
    /// pause until remount. The photo list's dependencies still run (see `update_photo_waits`). Through
    /// `follow_parked_order`, a growing list takes walk arrivals, and the orders that need dates or stars
    /// also take results from those reads. A parked roll ends
    /// AT ONCE when the folder to show is no longer its own: the app has no folder open, or
    /// the person opened another folder the ordinary way (that roll cannot be come back to, so its model and its
    /// stored tiles are not held while they browse elsewhere; the main session's ruling, 17 November 2026).
    pub(crate) fn frame(&mut self, app: &MainWindow, open: Option<&Path>) -> Option<NotifEntry> {
        if self.behind.is_some() || app.get_library_mounted() {
            self.update_behind(app, open);
        }
        let notice = self.update_frame(app, open);
        self.publish_compare(app);
        self.select_new_landed(app);
        notice.or(self.render_notice.take())
    }

    /// Hold the roll while a front page card's pair (or the Folders panel's open row's) opens its folder
    /// (`library_bridge::roll_held`).
    pub(crate) fn hold(&mut self, held: bool) {
        self.held = held;
    }
    pub(crate) fn is_held(&self) -> bool {
        self.held
    }
    /// Make the roll's list while the Library is not shown, for "Show all in photo view" ([`RollView::prepare_unshown`]).
    pub(crate) fn unshown(&mut self, on: bool) {
        self.unshown = on;
    }
    /// The list "Show all in photo view" opens, including the one being made behind a different Library.
    pub(crate) fn list(&self) -> Option<Arc<RollSnapshot>> {
        if self.unshown || self.behind.is_some() { self.unshown_list.clone() } else { self.shown_snapshot() }
    }

    /// "SHOW ALL IN PHOTO VIEW" WHILE THE LIBRARY IS NOT SHOWN (`roll_open.rs`; the owner, 1 December 2026: the Library
    /// "flashed for a moment before landing in photo view"): the roll's list is made for `open` as the shown Library makes
    /// it, from the same walk, order settings, dates and stars, with nothing drawn and nothing written to the window. The
    /// session starts (its tiles laid out for the roll's last width, or the window's before the Library was ever shown:
    /// the first frame with the Library shown lays them out again), arrivals are installed, and a picture with no tile
    /// asked for reads the order's dates and stars (`Picture::unshown`). The newest snapshot of the asked order is the
    /// list ([`RollView::list`]).
    fn prepare_unshown(&mut self, app: &MainWindow, open: Option<&Path>) {
        let Some(sort) = crate::roll_open::unshown_sort(window_folder_sort(app)) else {
            self.unshown_list = None;
            return;
        };
        if self.session.is_none() {
            let Some(root) = open else { return };
            let mut width = crate::inspection::RollSize::viewport(app);
            if width.width <= 0.0 {
                width.width = f64::from(app.window().size().to_logical(app.window().scale_factor()).width);
            }
            let size = CellSize::from_width(f64::from(self.sizes.target(app)));
            if width.width <= 0.0 || !self.start_session(app, root, width, size, false) { return; }
        }
        self.unshown_list = Self::unshown_order(self.session.as_mut().expect("a session"), app, self.gear.as_ref(), sort);
    }

    pub(crate) fn behind_folder(&self) -> Option<Rc<Path>> {
        self.behind.as_ref().map(|b| b.session.root.clone())
    }

    fn update_behind(&mut self, app: &MainWindow, open: Option<&Path>) {
        let target = crate::roll_open::behind_library().filter(|_| app.get_library_mounted());
        if self.behind.as_ref().is_some_and(|b| Some(b.session.root.as_ref()) != target.as_deref()) {
            let mut old = self.behind.take().unwrap();
            self.unshown_list = None;
            if !app.get_library_mounted() && Some(old.session.root.as_ref()) == open {
                // The photo landed. Continue the very same walk as its remaining folders join.
                self.end_session(app, true);
                self.monitor = old.monitor;
                self.session = Some(old.session);
            } else {
                old.session.model.cancel();
                if let Some(picture) = old.session.picture.take() { picture.end(&mut self.returns); }
            }
        }
        let Some(root) = target else { return };
        let Some(sort) = crate::roll_open::unshown_sort(window_folder_sort(app)) else {
            self.unshown_list = None;
            return;
        };
        if self.behind.is_none() {
            let monitor = self.monitor_factory.as_ref().and_then(|make| make(&root).ok());
            let width = crate::inspection::RollSize::viewport(app);
            let size = CellSize::from_width(f64::from(self.sizes.target(app)));
            let Some(session) = self.make_session(app, &root, width, size, monitor.as_ref(), true) else { return };
            self.behind = Some(Box::new(BehindLibrary { session, monitor }));
        }
        let s = &mut self.behind.as_mut().unwrap().session;
        self.unshown_list = Self::unshown_order(s, app, self.gear.as_ref(), sort);
    }

    fn unshown_order(s: &mut Session, app: &MainWindow, gear: Option<&Gear>, sort: crate::roll_model::PhotoSort)
        -> Option<Arc<RollSnapshot>> {
        s.follow_order(app, INSTALL_UNSHOWN, sort);
        s.follow_hide(app);
        s.accept_facts();
        if s.picture.is_none() && !s.no_picture {
            if let Some(gear) = gear {
                match Picture::unshown(s.model.drive.clone().unwrap_or_else(|| crate::read_scheduler::SessionDrive::new(s.root.to_path_buf())), gear) {
                    Ok(p) => s.picture = Some(p),
                    Err(e) => {
                        s.no_picture = true; // not tried again in this session
                        crate::support::log_event(&format!("library: the roll's thumbnail worker could not start: {e}"));
                    }
                }
            }
        }
        // A newly started worker can publish its default order before it processes the target's settings.
        let expected_layer = crate::counter_order::layer(app.get_roll_merge_by_time());
        let latest = s.model.snapshot().cloned().filter(|latest| latest.cut == s.requested
            && if latest.cut == Cut::Folder {
                latest.folder_sort == sort && latest.folder_order == s.folder_order && latest.merge_layer == expected_layer
            } else { latest.order.timeline.as_ref().is_some_and(|index| index.sort() == s.timeline_sort) })?;
        if let Some(picture) = s.picture.as_mut() { picture.parked_order(&latest); }
        Some(latest)
    }

    /// Start the roll's session on `root`: its walk, its watcher and the groups expanded since Falcon started. False:
    /// the model's workers could not start (said in the log).
    fn start_session(&mut self, app: &MainWindow, root: &Path, width: Viewport, size: CellSize, refreshing_volume: bool) -> bool {
        if self.monitor.is_none() {
            self.monitor = self.monitor_factory.as_ref().and_then(|make| make(root).ok());
        }
        let monitor = self.monitor.take();
        let session = self.make_session(app, root, width, size, monitor.as_ref(), false);
        self.monitor = monitor;
        let Some(mut session) = session else { return false };
        // Ordinary refreshes hand off immediately. A drive refresh can be
        // interrupted before its first snapshot, or while waiting for Timeline.
        if !refreshing_volume && !self.monitor.as_ref().is_some_and(|m| m.top_excluded()) {
            if let Some(again) = self.again.take() { again.apply(&mut session); }
        }
        self.session = Some(session);
        true
    }

    fn make_session(&mut self, app: &MainWindow, root: &Path, width: Viewport, size: CellSize,
        monitor: Option<&crate::roll_volumes::Monitor>, behind: bool) -> Option<Session> {
        let excluded = monitor.map_or(&[][..], |m| m.excluded());
        match (self.start)(root.to_path_buf(), width, size, excluded) {
            Ok(mut model) => {
                model.volume_feed = monitor.map(|m| m.begin_walk());
                if !behind {
                    if let Some((_, marks)) = self.kept_new_marks.take().filter(|(previous, _)| previous.as_ref() == root) {
                        model.new_marks = marks;
                    }
                    model.early_turns(std::mem::take(&mut self.early_review_turns));
                }
                crate::support::log_event("library: the roll's walk started");
                if !app.get_roll_merge_by_time() { model.merge_layer(crate::roll_model::MergeLayer(None)); }
                // The groups expanded since Falcon started (`roll_groups`): kept across folders, never saved.
                let expanded = groups::current();
                if !expanded.is_empty() { model.expanded(expanded); }
                let watch = self.gear.as_ref().filter(|_| root.is_absolute() && !excluded.iter().any(|path| root.starts_with(path))).and_then(|gear|
                    crate::roll_thumbs::watch::Watch::start(root.to_owned(), gear.wake.clone(), model.new_photo_events()?.clone()).ok());
                let mut session = Session { model, watch, root: root.into(), revision: 0, width, size, hide: false, anchor: None, requested: Cut::Folder, folder_order: Default::default(), folder_sort: (crate::support::SortMethod::Name, false), timeline_sort: (crate::support::SortMethod::Taken, false), hold_anchor: AnchorHold::None, target: Target::Top, restand: false, current: Current::First, outline_moved: false, keyed_card: None, choice: Default::default(), band_y: app.get_roll_band_y(), window_y: app.get_roll_view_y(), said: (0, 0), shown: None, dates: dates::Dates::new(std::time::Instant::now()), picture: None, no_picture: false, counted_scope: None, review_watch_live: false, timeline_asked: false, photo_marks: Vec::new(), frost: Default::default(), group_hold: None, again: Default::default(), take_in_restart: false };
                session.choice = choice::Choice::connected(self.selection.clone());
                Some(session)
            }
            Err(e) => {
                crate::support::log_event(&format!("library: the roll's workers could not start: {e}"));
                None
            }
        }
    }

    fn update_frame(&mut self, app: &MainWindow, open: Option<&Path>) -> Option<NotifEntry> {
        let _frame_caller = i_slint_renderer_femtovg::frame_trace::caller(app.window(), i_slint_renderer_femtovg::frame_trace::Cause::Roll);
        if self.kept_new_marks.as_ref().is_some_and(|(root, _)| Some(root.as_ref()) != open) {
            self.kept_new_marks = None;
        }
        if !self.returns.is_empty() {
            self.give_back();
        }
        // A normal file-operation refresh also has a gap between sessions. Do not
        // hand its monitor to a different folder opened in that gap.
        if self.monitor.as_ref().is_some_and(|m| Some(m.top.as_path()) != open) {
            self.again = None;
            self.monitor = None;
            self.volume_refresh = false;
        }
        if self.session.as_ref().is_some_and(|s| Some(s.root.as_ref()) == open) {
            if let Some(monitor) = &mut self.monitor {
                self.volume_refresh |= monitor.tick(|root| self.notice_requests.push(crate::operation_notices::NoticeRequest::VolumeDeparted(root)));
            }
        }
        if let Some(s) = self.session.as_mut() {
            // The photo view's marks of the last tick, also while the roll is parked (the photo view is what is shown).
            if !s.photo_marks.is_empty() { s.tell_marks(); }
            if let Some(p) = s.picture.as_mut() { p.mounted(app.get_library_mounted()); }
        }
        if !app.get_library_mounted() {
            self.parent_crumb = None;
            if self.session.is_some() { self.again = None; } // leaving the empty Library drops its held place
            edge_parked(app);
            if self.mounted {
                self.jump.clear(app);
                self.review_parked(app);
            } // the Library was just left: its large preview goes with it
            self.mounted = false;
            if self.session.as_ref().is_some_and(|s| Some(&*s.root) != open) {
                self.leave(app);
                self.kept_new_marks = None;
            } else if let Some(s) = self.session.as_mut() {
                s.abandon_empty_return();
                s.take_in_restart |= s.model.take_in_needs_restart();
                // Hand over review pages already requested before parking, irrespective of
                // the photo view's date/rating sort. No picture is drawn or requested here.
                if let Some(pages) = s.picture.as_ref().and_then(Picture::review_facts) {
                    for page in pages { s.model.review_page(page); }
                }
                self.prepare_return(app);
            }
            if self.unshown { self.prepare_unshown(app, open); }
            return None;
        }
        FRAMES.with(|n| n.set(n.get() + 1));
        // Stage 5, choosing: Ctrl or Shift pressed or let go changes the ghost or the origin preview (the bands).
        let previews = (app.get_sel_ctrl_preview(), app.get_sel_preview());
        if previews != self.previews {
            self.previews = previews;
            app.window().request_redraw();
        }
        let (width, size) = self.geometry(app);
        let view = f64::from(app.get_roll_view_h());
        if let Some(old) = self.session.as_ref().filter(|s| Some(&*s.root) != open) {
            // Showing the Library on a folder above the photo view keeps that photo list.
            if self.mounted && !open.is_some_and(|root| old.root.starts_with(root)) {
                if let Some(selection) = self.selection.as_ref().filter(|s| !s.photos.borrow().is_empty()) {
                    selection.clear();
                }
            }
            self.leave(app);
            self.kept_new_marks = None;
        }
        // A card's pair is opening another folder: no roll on the one open now (a parked one goes too).
        if self.held {
            if self.session.is_some() { self.leave(app); }
            return None;
        }
        let refreshing_volume = self.volume_refresh && (self.shown_snapshot().is_some() || self.again.is_some());
        if refreshing_volume {
            self.restart_walk(app, true);
        }
        let parked = self.session.is_some();
        if self.session.is_none() {
            let (Some(root), true) = (open, width.width > 0.0) else { return None };
            if !self.start_session(app, root, width, size, refreshing_volume) { return None; }
            // Back or Forward to this folder's Library: its Folder | Timeline and level as they were, asked of the order
            // worker by this frame's `follow_order` below.
            apply_cut_for(app, root);
        }
        // The entry: the first frame with a roll since the Library was mounted (a new roll, or a parked one again).
        let entering = !std::mem::replace(&mut self.mounted, true);
        if entering { self.panel_open.reset(); }
        if entering && parked { self.check_review_counts(); }
        let s = self.session.as_mut().expect("a session");
        let outline_moved = std::mem::take(&mut s.outline_moved);
        // THE TARGET (`roll_stand`). The person moved the roll themselves (the scroller's place is not the one the
        // last frame left: a plain wheel step; or the scroll bar asked for a position): the target is dropped. Then
        // an entry takes the photo the photo view shows. A parent click carries the Library's photo
        // into the new roll. Other new rolls start at the top. A jump while shown (the Resume button:
        // `roll_stand::jumped`) sets it the same way, as at an entry over the roll kept. A folder dropped on the
        // Library that is this roll's own: the top.
        let band_y = app.get_roll_band_y();
        let seek = self.seek.take();
        let stepped = band_y != s.band_y;
        if stepped && !entering {
            self.scroll_travel += f64::from((band_y - s.band_y).abs()) / view.max(1.0);
        }
        if matches!(seek, Some(Seek::Heading(_) | Seek::Fraction(_))) || stepped {
            self.parent_crumb = None;
            self.again = None;
            s.manual_scroll();
        }
        let jumped = roll_stand::take_jump();
        let parent = self.parent_crumb.take_if(|(root, _)| root.as_path() == s.root.as_ref());
        let set = if let Some((_, photo)) = parent {
            roll_stand::entered(Some(photo), parked)
        } else if (entering || jumped) && !refreshing_volume {
            roll_stand::entered(self.photo.as_ref().and_then(|photo| photo()), parked)
        } else { None };
        let set = if roll_stand::take_top(&s.root) { Some(Target::Top) } else { set };
        let aimed = set.is_some();
        if let Some(target) = set {
            self.again = None;
            s.hold_anchor = AnchorHold::None;
            s.current = Current::aimed(&target);
            s.target = target;
            s.restand = true;
            if jumped && !entering {
                // The outline moves with the roll held still too (a wholly uncovered photo), as a key's move asks.
                use slint::ComponentHandle;
                app.window().request_redraw();
            }
        }
        s.follow_order(app, INSTALL_PER_FRAME, window_folder_sort(app));
        let resized = width.width > 0.0 && (width != s.width || size != s.size);
        if resized {
            s.width = width;
            s.size = size;
            s.model.layout(width, size);
        }
        let hide = s.follow_hide(app);
        // One bounded batch per tick: dates (a slice's one re-order), placements and mark folders.
        s.accept_facts();
        let latest = s.model.snapshot().cloned()?;
        // A superseded publication must never replace the displayed picture.
        let snapshot = if latest.cut == s.requested {
            latest
        } else if let Some(shown) = &s.shown {
            // Waiting for an order switch can retain its photo membership. Its geometry
            // must still follow a resize in this frame.
            if let Some(layout) = shown.layout.resized(s.width, s.size) {
                Arc::new(RollSnapshot { revision: latest.revision, layout, ..(**shown).clone() })
            } else { shown.clone() }
        } else if latest.cut == Cut::Folder {
            latest
        } else {
            return None;
        };
        if let Some(again) = self.again.take_if(|_| snapshot.cut == s.requested && !self.volume_refresh
            && !self.monitor.as_ref().is_some_and(|m| m.top_excluded())) {
            again.apply(s);
        }
        let total = TOP_PAD + snapshot.layout.height() + end_pad(app);
        // A background publication may have moved the pressed photo.
        // An explicit view change or a resize still invalidates the hit.
        let jump = if let Some(Seek::Jump(i)) = seek {
            self.jump.seek(app, &snapshot, total - view, i).filter(|_| snapshot.cut == s.requested && !entering)
        } else { None };
        let seek = seek.filter(|to| !matches!(to, Seek::Jump(_)) || jump.is_some());
        if jump.is_some() {
            self.again = None;
            s.manual_scroll();
        }
        let mut pos = self.scroll.pos(band_y);
        let window_y = app.get_roll_view_y();
        // If the old order had another tick after the key, that tick would have saved the visible outline's
        // anchor. Take it from the old layout now when the reordered photos beat that tick.
        let reorder_after_move = outline_moved && !entering && !aimed && !resized && window_y == s.window_y
            && seek.is_none() && s.hold_anchor == AnchorHold::None && s.group_hold.is_none()
            && snapshot.cut == s.requested
            && s.shown.as_ref().is_some_and(|old| {
                old.cut == snapshot.cut && old.merge_layer == snapshot.merge_layer
                    && old.folder_order == snapshot.folder_order && old.folder_sort == snapshot.folder_sort
                    && !Arc::ptr_eq(&old.order.photos, &snapshot.order.photos)
            });
        // THE PERSON'S OWN STEP COMES FIRST. A wheel step since the last frame has moved the roll in the snapshot it
        // is shown with: the anchor is taken THERE, now, so a new snapshot entered in this same frame keeps the step.
        // (Before 17 November 2026 the anchor of the frame before won: while a folder was being read, when most
        // frames enter a new snapshot, the wheel did nothing until the read ended.)
        if stepped || reorder_after_move {
            if let Some(shown) = &s.shown {
                if let Some(anchor) = scroll_anchor(shown, pos, view, s.current, s.anchor) {
                    s.anchor = Some(anchor);
                }
            }
        }
        let mut moved = None;
        let fresh = snapshot.revision != s.revision;
        if fresh && !entering && !aimed {
            if let Some(old) = s.shown.as_ref().filter(|old| old.merge_layer != snapshot.merge_layer) {
                s.anchor = old.anchor_for(pos - TOP_PAD, view, s.current.photo(old), None);
                s.target = Target::Free;
            }
        }
        let origin_delta = f64::from(window_y - s.window_y);
        s.window_y = window_y;
        let shifted = !entering && !aimed && origin_delta != 0.0;
        if shifted {
            // The offset is measured from the roll. Its change is the opposite of the roll's move in the window.
            if let Some(anchor) = &mut s.anchor {
                anchor.offset -= origin_delta;
            }
            if let Some(old) = &s.shown {
                s.target.shift_origin(old, pos, origin_delta);
            }
        }
        if fresh || std::mem::take(&mut s.restand) || shifted {
            // A new order or layout, or a target just set: the roll stands at its target or restores its saved anchor.
            let at = roll_stand::Place { pos, view, total, open: (0.0, view - BAR_REACH) };
            match s.target.stand(&snapshot, at) {
                Some(p) => pos = p,
                None if fresh || shifted => {
                    if let Some(p) = s.anchor.and_then(|a| pos_for(&snapshot, a)) {
                        pos = p;
                    }
                }
                None => {}
            }
            // A group just expanded or combined: its heading stands where it was clicked (`roll_groups`).
            if let Some(p) = s.group_hold.as_ref().filter(|_| fresh).and_then(|hold| hold.pos_in(&snapshot)) {
                pos = p;
                s.group_hold = None;
            }
            moved = Some(self.scroll.place(pos, total, view));
        }
        if fresh {
            s.settle_again(&snapshot); // a fresh walk's outline and choice, once their photos are there
        }
        if s.choice.is_shared() {
            s.choice.sync(&snapshot);
        }
        let mut notice = None;
        if fresh {
            notice = helper_notice_entry(app, snapshot.progress, snapshot.helper_exclusions, hide);
            s.revision = snapshot.revision;
            let said = (walk_state(snapshot.progress), failed_folders(&snapshot));
            if said != s.said {
                s.said = said;
                crate::support::log_event(&format!(
                    "library: the roll's walk: state {} ({} folders could not be read), {} photos in {} slices",
                    said.0,
                    said.1,
                    snapshot.order.photos.len(),
                    snapshot.order.slices.len()
                ));
                app.set_roll_walk_state(said.0);
                app.set_roll_failed_folders(said.1 as i32);
            }
            // The roll's own folder could not be read: the folder with an x and the words; a walk that lists it again
            // (its drive back) takes them away.
            let unreadable = root_unreadable(&snapshot);
            if app.get_roll_unreadable() != unreadable {
                app.set_roll_unreadable(unreadable);
            }
        }
        if let Some(to) = seek {
            pos = match to {
                Seek::Fraction(f) => {
                    let to = f64::from(f.clamp(0.0, 1.0)) * (total - view).max(0.0);
                    self.scroll_travel += (to - pos).abs() / view.max(1.0);
                    to
                }
                // The heading stands as the roll's first heading stands at its very top: `TOP_PAD` under the roll's
                // upper edge (the roll's place is the heading's top; `place` keeps it within the roll's range).
                Seek::Heading(y) => y,
                Seek::Jump(_) => {
                    let to = jump.expect("validated jump");
                    self.scroll_travel += (to - pos).abs() / view.max(1.);
                    to
                }
            };
            moved = Some(self.scroll.place(pos, total, view));
        } else if moved.is_none() {
            moved = self.scroll.rebase(band_y, total, view);
        }
        if let Some(y) = moved {
            if y != band_y {
                app.set_roll_band_y(y);
            }
            pos = self.scroll.pos(y);
        }
        s.band_y = moved.unwrap_or(band_y);
        if s.hold_anchor == AnchorHold::None {
            if snapshot.cut != s.requested {
                // A pick before the first picture can still show Folder for a frame. Take its
                // photo now that it exists, before accepting the requested order.
                if let Some(anchor) = snapshot.anchor_for(pos - TOP_PAD, view - BAR_REACH,
                    s.current.photo(&snapshot), None) {
                    s.anchor = Some(anchor);
                    s.hold_anchor = AnchorHold::Switch;
                    s.target = Target::Free;
                }
            } else if let Some(anchor) = scroll_anchor(&snapshot, pos, view, s.current, s.anchor) {
                s.anchor = Some(anchor);
            }
        }
        FRAME_WORK.with(|n| n.set(n.get() + usize::from(s.anchor.is_some())));
        // The picture is drawn in `render`, when the window draws: ask for that when this view is not the one drawn
        // or a batch of thumbnails waits to be recorded (the first picture of a session is asked for here too).
        if let (Some(picture), Some(previous)) = (&mut s.picture, &s.shown) {
            picture.snapshot_sources_changed(previous, &snapshot);
        }
        let top = pos - TOP_PAD - f64::from(app.get_under_top());
        if self.gear.is_some() && !s.no_picture && s.picture.as_ref().is_none_or(|p| p.wants_frame(app, snapshot.revision, top)) {
            use slint::ComponentHandle;
            app.window().request_redraw();
        }
        if fresh || entering || aimed || stepped || seek.is_some() {
            let previous = s.current;
            s.current.follow(&s.target, s.shown.as_deref(), &snapshot);
            if fresh || entering || aimed || previous != s.current {
                Self::counter(app, &snapshot, s.current.rank(&snapshot));
            }
        }
        // Report this snapshot's photo ranks. Anchor placement and band rebasing do not
        // reset the resting clock; only the person's own scroll/seek does.
        if let Some((ranks, resting)) = s.dates.view(&snapshot, pos - TOP_PAD,
            view - BAR_REACH, stepped || seek.is_some(), std::time::Instant::now()) {
            s.model.view(&snapshot, ranks, resting);
        }
        s.dates.publish(app, s.requested, Some(&snapshot));
        self.jump.frame(app, &snapshot, pos, total - view, s.picture.as_mut(), self.gear.as_ref());
        self.turns.shown = Arc::downgrade(&snapshot);
        s.shown = Some(snapshot);
        let band_h = Scroll::band_h(total, view) as f32;
        if app.get_roll_band_h() != band_h {
            app.set_roll_band_h(band_h);
        }
        let (frac, vis) = (if total > view { (pos / (total - view)) as f32 } else { 0.0 }, if total > 0.0 { (view / total).min(1.0) as f32 } else { 1.0 });
        if app.get_roll_bar_frac() != frac {
            app.set_roll_bar_frac(frac);
        }
        if app.get_roll_bar_vis() != vis {
            app.set_roll_bar_vis(vis);
        }
        // LB7 C: the soft top edge shows while the roll is scrolled from its very top (the window's `roll-edge`).
        edge_from_place(app, pos > 0.0);
        if fresh || stepped || moved.is_some() || self.hover.dirty() {
            self.refresh_hover(app);
        } else {
            self.hover_current(app, self.hover.photo(app)); // the current photo may have moved under a resting pointer
        }
        self.review_frame(app); // the Review panel over the Library: its counts, and its rows while it is open
        notice
    }
}

#[cfg(test)]
#[path = "roll_view_tests.rs"]
mod tests;

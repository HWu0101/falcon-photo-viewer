//! THE ROWS OF A FOLDER'S MENU IN THE TITLE BAR'S FOLDER ROW, FROM THE FOLDER FACTS SERVICE. The "›" after a folder's
//! name in the row opens the menu of the folders INSIDE that folder (the owner, 1 December 2026: "the dropdown arrow
//! should no longer only always stay on the active folder but show as a hover on every folder level"; and of what a
//! "›" lists: "it shows its subfolders nested/folded inside it (which aligns with what the arrow visually indicates)
//! instead of ones at same level"). `main_window.slint`, `rowmenu`; its rows `FolderRow`, one a `FolderLine`. This
//! file asks the service for them and writes what arrives into the window's `row-menu-rows`. It lists no folder,
//! counts no photo, reads no review file and decodes no picture itself (`CONTRACT-STAGE6-folder-facts.md`).
//!
//! - WHICH FOLDER: the menu's (`row-menu-path`) while a menu is open; else the folder of the row the pointer is on
//!   (`row-hover-path`), and when the pointer has left the row, the one it had.
//! - WHEN IT ASKS. The pointer at rest on a folder of the row (on its name or its "›" for [`REST`]): its NAMES only
//!   (one directory read on a worker, nothing built for a menu that is not open), so a press on its "›" opens the
//!   menu with its names in the first frame. A pointer passing over the row asks nothing; leaving the row, or going
//!   to another folder, retires the names' ticket (a job still queued is skipped, a late answer makes no rows). The
//!   menu open: "inside" that folder, one cover a folder, at once. The service keeps what it found for a folder while
//!   that is still true, so a second opening is answered at once.
//! - WHAT IS SHOWN MEANWHILE: the rows of the last opening stay in the window while the folder is the same, so the
//!   menu opens filled and each fact is replaced in place when its fresh answer arrives, only where the answer
//!   changes what the row shows (`State::update`: a repeated fact keeps the row's picture and marks, so it uploads
//!   and draws nothing again). The window keeps the menu made while it is closed (`row-menu-kept`), so a later
//!   opening shows those rows as drawn; the kept menu goes when its rows become another folder's ([`State::switch`]
//!   while it is closed) and when the open folder changes ([`tick`]). Another folder empties the rows,
//!   for a menu in the same event that switches it ([`follow`], from the window's `row-menu-switched`), so a menu
//!   never shows, nor lets a click open, another folder's rows.
//! - HOW THE ANSWERS ARRIVE: [`tick`] drains the ticket each tick (never a callback from a worker): the names at
//!   once, then each folder's count, its marks and its first readable local picture. The tick stays at its full rate
//!   while a ticket has work or answers, and while a rest is being timed ([`pending`], in the tick's list of live
//!   work), and no longer.
//! - WHEN IT STOPS: the menu's ticket is dropped, which cancels the request, when the menu closes and when its folder
//!   is another one.
//! - WHICH ROW IS MARKED: the folder that is next in the row's path (in the open folder's parent's menu: the open
//!   folder), found by its path ([`same_folder`]: compared name by name, without regard to letter case on Windows,
//!   where a path the person typed and the name on disk may differ in case; exactly elsewhere). No file is touched
//!   for it (the folder identity helper reads the disk, which the interface thread never does).
//! - WHAT THE PERSON SEES FIRST: the menu opens with the marked row in view (`row-menu-open-at`), so once the names
//!   are known the request's order is changed to that row and its neighbours, nearest first ([`nearest_first`]; with
//!   the marked row first in its list, or no marked row, that is the top down, the order asked in), and the rows the
//!   menu's body draws ([`in_view`]: not the few more the window holds) are told to the service as the rows in view
//!   (`Ticket::view`: nothing already answered or under way is asked again). When the person scrolls, the rows then
//!   in view are told, nearest the middle of them first. The service works a few folders at a time in that order.
//! - WHICH ROWS THE WINDOW HOLDS: only the folders near the menu's view ([`near_view`]: as many as the window is tall,
//!   and a few more each way), written in place as the menu scrolls; the room of the folders before and after them
//!   is two numbers (`row-menu-before`, `row-menu-after`), so the list is as tall as all of them. A menu of 150
//!   folders makes about 40 rows, not 150 (panel24, 1 December 2026: making every row in the opening's frame was the
//!   lag of the menu's opening).
//! - Falcon's own folders (Picks, Rejected, an export folder) are listed like any other (the owner, 29 November 2026:
//!   "q2 a"); `FolderLine.own` says which they are.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::folder_facts::{Cover, Fact, Folder, FolderFacts, Mark, Own, Purpose, Request, Ticket};
use crate::ui;

/// The marks bar's width in a menu's folder row (`MarksBar`'s own default in folder_parts.slint), in px of the
/// interface: the widest bar that draws these rows' marks.
const BAR_WIDTH: f32 = 90.0;

/// How long the pointer stays on a folder of the row (its name or its "›") before that folder's names are asked: a
/// pointer on its way across the row asks nothing. The app's tooltips wait 600 ms, written in their one place, not as
/// a constant; this rest is shorter so the names are in before a press that follows it.
pub(crate) const REST: Duration = Duration::from_millis(150);

/// A folder row's pitch in the menu (main_window.slint, `rowmenu`: the rows stand 44 px apart).
const PITCH: f32 = 44.0;
/// The rows the window holds beyond the most a view can show, each way.
const MARGIN: usize = 4;

/// The folders the window holds, of `total`: as many as a view as tall as the window (`window_h`) can show and
/// [`MARGIN`] more each way, from `MARGIN` above the first one in view (`scroll` px down the list). Before the menu
/// has said where it stands (`scroll` below 0) they are the ones around the open folder's row (`open_at`), which the
/// menu opens on.
pub(crate) fn near_view(total: usize, open_at: i32, scroll: f32, window_h: f32) -> std::ops::Range<usize> {
    let n = ((window_h / PITCH).ceil().max(1.0) as usize + 2 * MARGIN).min(total);
    let first = if scroll < 0.0 {
        usize::try_from(open_at).unwrap_or(0).saturating_sub(n / 2)
    } else {
        ((scroll / PITCH).floor() as usize).saturating_sub(MARGIN)
    };
    let first = first.min(total - n);
    first..first + n
}

/// The folders a person sees, of `total`: the rows the menu's body draws in its height (`body_h`, above the action
/// rows) at `scroll` px down the list; before the menu has said where it stands (`scroll` below 0), where its body
/// stands at the opening (`menu_panel.slint`, `viewport-y`: the open folder's row `open_at` at the body's middle,
/// held at the list's two ends; the top with no open row). Each row stands at `gap + i * PITCH` and is
/// `PITCH - gap` tall; the list is `total * PITCH + gap` tall.
pub(crate) fn in_view(total: usize, open_at: i32, scroll: f32, body_h: f32, gap: f32) -> std::ops::Range<usize> {
    if total == 0 || body_h <= 0.0 {
        return 0..0;
    }
    let top = if scroll >= 0.0 {
        scroll
    } else if open_at >= 0 {
        let list_h = total as f32 * PITCH + gap;
        let middle = gap + open_at as f32 * PITCH + (PITCH - gap) / 2.0;
        (middle - body_h / 2.0).min(list_h - body_h).max(0.0)
    } else {
        0.0
    };
    let first = ((top / PITCH).floor().max(0.0) as usize).min(total - 1);
    let end = (((top + body_h - gap) / PITCH).ceil().max(0.0) as usize).clamp(first + 1, total);
    first..end
}

struct Line {
    path: PathBuf,
    /// The count found at least one own photo and every own photo was online-only.
    /// Folder::cloud describes the directory entry, and the drawn FolderLine.cloud describes its first cover.
    photos_all_online_only: bool,
}

#[derive(Default)]
struct State {
    /// The request of the menu that is open now (none while it is closed).
    ticket: Option<Ticket>,
    /// The names-only request of the folder the pointer rests on (none once answered, and while a menu is open).
    warm: Option<Ticket>,
    /// The folder of the row the pointer is on and since when (none while it is off the row or a menu is open).
    rest: Option<(PathBuf, Instant)>,
    /// The names-only requests of a folder the pointer rested on, made so far (the tests count them).
    #[cfg(test)]
    warm_asked: usize,
    /// The folder the rows are inside.
    folder: Option<PathBuf>,
    /// That folder's names have arrived (from either request).
    named: bool,
    /// The folder next in the row's path after `folder`: its row is the marked one.
    next: Option<PathBuf>,
    /// The rows' folders, in the rows' order (each fact is applied by its folder's full path).
    lines: Vec<Line>,
    /// Every folder's row, in the rows' order.
    all: Vec<ui::FolderLine>,
    /// The rows the window holds: `all[shown]`.
    rows: Rc<VecModel<ui::FolderLine>>,
    shown: std::ops::Range<usize>,
    /// This opening's request has been aimed at the marked row.
    aimed: bool,
    /// The rows a person sees ([`in_view`]), as last told to the service.
    view: std::ops::Range<usize>,
    /// The open folder at the last tick: when it changes, the window's kept menu goes (`row-menu-kept`).
    open_now: Option<PathBuf>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

#[cfg(test)]
thread_local! {
    /// Every row written into the window's rows on this thread, in place or as a new set (the tests count them).
    pub(crate) static MENU_ROW_WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn count_writes(n: usize) {
    MENU_ROW_WRITES.with(|w| w.set(w.get() + n));
}

#[cfg(not(test))]
fn count_writes(_: usize) {}

thread_local! {
    /// One picture and one marks list, put in both rows' place while [`shows_same`] compares their other facts.
    static NEUTRAL: (ModelRc<ui::FolderMark>, slint::Image) =
        (ModelRc::default(), slint::Image::from_rgba8(slint::SharedPixelBuffer::new(1, 1)));
}

fn same_option(a: Option<&Path>, b: Option<&Path>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_folder(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Whether two paths name the same folder, name by name: without regard to letter case on Windows, exactly elsewhere.
pub(crate) fn same_folder(a: &Path, b: &Path) -> bool {
    let (mut a, mut b) = (a.components(), b.components());
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) => {
                let same = if cfg!(windows) {
                    x.as_os_str().to_string_lossy().to_lowercase() == y.as_os_str().to_string_lossy().to_lowercase()
                } else {
                    x == y
                };
                if !same {
                    return false;
                }
            }
            _ => return false,
        }
    }
}

/// The rows' places in the order the service should work them: the open folder's row, then its neighbours, the
/// nearest first (the row after before the row before).
pub(crate) fn nearest_first(n: usize, open: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| (i.abs_diff(open), i < open));
    order
}

/// A folder's marks as the bar can show them: at most one a real pixel of the bar (`slots`), in the bar's order;
/// where several fall on one pixel the last of them is kept, as the bar draws the later mark over the earlier. So a
/// folder of thousands of marked photos makes no more marks than the bar has pixels.
pub(crate) fn thin(marks: &[Mark], slots: usize) -> Vec<ui::FolderMark> {
    let slots = slots.max(1);
    let mut kept: Vec<Option<ui::FolderMark>> = vec![None; slots];
    for m in marks {
        let at = m.at.clamp(0.0, 1.0);
        kept[((at * slots as f32) as usize).min(slots - 1)] = Some(ui::FolderMark { at, reject: m.reject });
    }
    kept.into_iter().flatten().collect()
}

/// Whether two folder rows show the same: every fact equal, the marks equal one by one, and the pictures the same
/// picture or the same pixels. Slint's `==` compares two pictures, and two marks lists, by which buffer they are, not
/// by what they hold, and calls two empty pictures different; so the other facts are compared with one shared picture
/// and marks list in both. It stops at the first difference (a scroll step compares every row near the view, each
/// against another folder's).
pub(crate) fn shows_same(a: &ui::FolderLine, b: &ui::FolderLine) -> bool {
    let facts = NEUTRAL.with(|(m, i)| {
        ui::FolderLine { marks: m.clone(), thumb: i.clone(), ..a.clone() } == ui::FolderLine { marks: m.clone(), thumb: i.clone(), ..b.clone() }
    });
    facts
        && (a.marks == b.marks || (a.marks.row_count() == b.marks.row_count() && a.marks.iter().zip(b.marks.iter()).all(|(x, y)| x == y)))
        && (a.thumb == b.thumb
            || (a.thumb.size() == b.thumb.size()
                && match (a.thumb.to_rgba8(), b.thumb.to_rgba8()) {
                    (Some(x), Some(y)) => x.as_bytes() == y.as_bytes(),
                    (None, None) => true,
                    _ => false,
                }))
}

fn line(f: &Folder, open: bool) -> ui::FolderLine {
    ui::FolderLine {
        name: f.name.as_str().into(),
        path: f.path.display().to_string().into(),
        open,
        readable: f.readable,
        own: match f.own {
            Own::Ordinary => 0,
            Own::Picks => 1,
            Own::Rejected => 2,
            Own::Export => 3,
        },
        ..Default::default()
    }
}

/// The folder the row shows as open (its active item).
fn open_folder(app: &ui::MainWindow) -> Option<PathBuf> {
    app.get_tb_row().iter().find(|it| it.active).map(|it| PathBuf::from(it.path.as_str()))
}

/// The published names' folders, in the path's order (the Library's row shows no file's name; the photo view's ends
/// with it).
fn path_folders(app: &ui::MainWindow) -> Vec<PathBuf> {
    app.get_tb_crumbs().iter().filter(|c| !c.file).map(|c| PathBuf::from(c.path.as_str())).collect()
}

fn path_of(text: slint::SharedString) -> Option<PathBuf> {
    (!text.is_empty()).then(|| PathBuf::from(text.as_str()))
}

impl State {
    /// The rows' folder is `want` from now: when it is another folder, the rows were inside the one that left, and so
    /// were the requests; the rows empty.
    fn switch(&mut self, app: &ui::MainWindow, want: &Path) {
        if !same_option(self.folder.as_deref(), Some(want)) {
            // A closed menu kept made goes with its rows (an open one is the folder's that just opened: it stays, and
            // the rows it shows are the new folder's).
            if !app.get_row_menu_open() {
                app.set_row_menu_kept(false);
            }
            self.ticket = None;
            self.warm = None;
            self.clear(app);
            self.folder = Some(want.to_path_buf());
        }
    }

    fn clear(&mut self, app: &ui::MainWindow) {
        self.lines.clear();
        self.all.clear();
        self.named = false;
        app.set_row_menu_open_at(-1);
        self.show(app);
    }

    /// Writes the rows near the menu's view into the window: in place where the window holds as many as before (a
    /// scroll step, a fact), the whole set where their number changed (the names arrived). A slot whose row shows the
    /// same already is not written ([`shows_same`]: the same folders' names again at a later opening write nothing).
    fn show(&mut self, app: &ui::MainWindow) {
        let window_h = app.window().size().height as f32 / app.window().scale_factor();
        let near = near_view(self.all.len(), app.get_row_menu_open_at(), app.get_row_menu_scroll(), window_h);
        if near.len() == self.rows.row_count() {
            for (slot, line) in self.all[near.clone()].iter().enumerate() {
                if !self.rows.row_data(slot).is_some_and(|row| shows_same(&row, line)) {
                    self.rows.set_row_data(slot, line.clone());
                    count_writes(1);
                }
            }
        } else {
            crate::late_frames::count!("list_rebuilds"); // the recorder for late pictures: the rows near the view made again
            crate::late_frames::count!("list_rows", near.len());
            self.rows.set_vec(self.all[near.clone()].to_vec());
            count_writes(near.len());
        }
        let (before, after) = (near.start as f32 * PITCH, (self.all.len() - near.end) as f32 * PITCH);
        if app.get_row_menu_before() != before {
            app.set_row_menu_before(before);
        }
        if app.get_row_menu_after() != after {
            app.set_row_menu_after(after);
        }
        self.shown = near;
    }

    /// Marks the row of the folder next in the path (none: no row), says its place, and writes the rows near the view
    /// (the menu opens on the marked row).
    fn mark(&mut self, app: &ui::MainWindow) {
        let mut open_at = -1;
        for (i, (line, row)) in self.lines.iter().zip(self.all.iter_mut()).enumerate() {
            let open = self.next.as_deref().is_some_and(|d| same_folder(d, &line.path));
            if open {
                open_at = i as i32;
            }
            row.open = open;
        }
        app.set_row_menu_open_at(open_at);
        self.show(app);
    }

    /// The names: the rows in the order received. A folder that had a row keeps its facts (the count, the marks, the
    /// picture) until its fresh ones arrive, so nothing blinks when the same folder's menu opens again.
    fn names(&mut self, app: &ui::MainWindow, folders: &[Folder]) {
        let open_dir = self.next.clone();
        self.named = true;
        let mut old: HashMap<_, _> = self.lines.drain(..).zip(self.all.drain(..))
            .map(|(line, row)| (line.path, (line.photos_all_online_only, row)))
            .collect();
        let mut open_at = -1;
        let lines: Vec<ui::FolderLine> = folders
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let open = open_dir.as_deref().is_some_and(|d| same_folder(d, &f.path));
                if open {
                    open_at = i as i32;
                }
                let fresh = line(f, open);
                let kept = old.remove(&f.path).filter(|_| f.readable);
                self.lines.push(Line {
                    path: f.path.clone(),
                    photos_all_online_only: kept.as_ref().is_some_and(|(all, _)| *all),
                });
                match kept {
                    Some((_, row)) => ui::FolderLine { name: fresh.name, path: fresh.path, open, readable: true, own: fresh.own, ..row },
                    None => fresh,
                }
            })
            .collect();
        self.all = lines;
        app.set_row_menu_open_at(open_at);
        self.show(app);
    }

    /// A fact for `folder`'s row: written into the row, and into the window where the window holds it, unless it
    /// changes nothing the row shows ([`shows_same`]). The menu's later openings are answered from what the service
    /// keeps, so their facts repeat what the rows already show; a repeated fact writes nothing, and the row keeps its
    /// picture and its marks (a new picture is a new upload to the graphics card and a new drawing of its rounded
    /// clip, the same pixels again).
    fn update(&mut self, folder: &Path, change: impl FnOnce(&mut Line, &mut ui::FolderLine)) {
        if let Some((i, line)) = self.lines.iter_mut().enumerate().find(|(_, line)| line.path == folder) {
            let mut l = self.all[i].clone();
            change(line, &mut l);
            if shows_same(&self.all[i], &l) {
                return;
            }
            if self.shown.contains(&i) {
                self.rows.set_row_data(i - self.shown.start, l.clone());
                count_writes(1);
            }
            self.all[i] = l;
        }
    }

    fn apply(&mut self, app: &ui::MainWindow, fact: Fact) {
        match fact {
            Fact::Names(folders) => self.names(app, &folders),
            // A folder that cannot be read keeps its name and loses the rest (the menu's own folder: no row is its).
            Fact::Unreadable(folder) => self.update(&folder, |line, l| {
                line.photos_all_online_only = false;
                *l = ui::FolderLine { name: l.name.clone(), path: l.path.clone(), open: l.open, own: l.own, ..Default::default() };
            }),
            Fact::Counts { folder, counts } => self.update(&folder, |line, l| {
                line.photos_all_online_only = counts.photos_all_online_only();
                l.counted = true;
                l.photos = i32::try_from(counts.photos).unwrap_or(i32::MAX);
                l.folders = i32::try_from(counts.folders).unwrap_or(i32::MAX);
                l.only_folders = counts.photos == 0 && counts.folders + counts.own_folders > 0;
                l.kind = i32::from(counts.with_raw > 0) + 2 * i32::from(counts.finished_only > 0);
            }),
            Fact::Marks { folder, marks } => {
                // One mark a real pixel of the bar at this display's scale.
                let slots = (BAR_WIDTH * app.window().scale_factor()).ceil().max(1.0) as usize;
                self.update(&folder, |_, l| {
                    l.marks = ModelRc::new(VecModel::from(thin(&marks.positions, slots)));
                    l.picks = i32::try_from(marks.picks).unwrap_or(i32::MAX);
                    l.rejects = i32::try_from(marks.rejects).unwrap_or(i32::MAX);
                });
            }
            // The folder's cover, made once here from the buffer the service prepared for the display.
            Fact::Cover { folder, slot: 0, result } => self.update(&folder, |_, l| match result {
                Cover::Picture(pixels) => {
                    l.thumb = slint::Image::from_rgba8(pixels);
                    l.thumb_valid = true;
                    l.cloud = false;
                }
                Cover::CloudOnly => {
                    l.thumb = slint::Image::default();
                    l.thumb_valid = false;
                    l.cloud = true;
                }
                Cover::Failed | Cover::NoPhoto => {
                    l.thumb = slint::Image::default();
                    l.thumb_valid = false;
                    l.cloud = false;
                }
            }),
            Fact::Cover { .. } | Fact::Entry(_) | Fact::PinMarksUnavailable(_) => {}
        }
    }
}

/// Each tick, after the row is decided (`title_row::tick`, which closes the menu when the open folder is another one
/// or the menu's folder left the path). Returns the row's open folder.
pub(crate) fn tick(app: &ui::MainWindow, facts: &FolderFacts) -> Option<PathBuf> {
    let now = open_folder(app);
    let open = app.get_row_menu_open();
    let path = path_folders(app);
    let want = path_of(if open { app.get_row_menu_path() } else { app.get_row_hover_path() });
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        // Another open folder: the menu kept made while it is closed goes (it goes at its closing if it is open).
        if !same_option(s.open_now.as_deref(), now.as_deref()) {
            s.open_now = now.clone();
            app.set_row_menu_kept(false);
        }
        if let Some(want) = want.as_deref() {
            s.switch(app, want);
        }
        let Some(folder) = s.folder.clone() else { return };
        // The marked row: the folder next in the path (it changes while the same menu's folder stays).
        let next = path.iter().position(|p| same_folder(p, &folder)).and_then(|i| path.get(i + 1)).cloned();
        if !same_option(s.next.as_deref(), next.as_deref()) {
            s.next = next;
            s.mark(app);
        }
        if !open {
            s.ticket = None; // dropping the ticket cancels its request
            // The next opening stands on the open folder's row until the menu says where it stands. A menu kept made
            // stands where it stood (it is made anew after the person moved it): its rows stay where they are.
            if app.get_row_menu_scroll() >= 0.0 && !app.get_row_menu_kept() {
                app.set_row_menu_scroll(-1.0);
                s.show(app);
            }
            // The pointer's rest, timed from when it came to this folder (its name or its "›"). Off the row, or on to
            // another folder: the names' ticket is retired (dropped: a queued job is skipped, a late answer unread).
            match want.as_deref() {
                None => {
                    s.rest = None;
                    s.warm = None;
                }
                Some(h) if !s.rest.as_ref().is_some_and(|(f, _)| same_folder(f, h)) => {
                    s.rest = Some((h.to_path_buf(), Instant::now()));
                    s.warm = None;
                }
                Some(_) => {}
            }
            // The pointer at rest on this folder: its names, once, so its menu opens with them.
            let rested = s.rest.as_ref().is_some_and(|(_, since)| since.elapsed() >= REST);
            if rested && !s.named && s.warm.is_none() {
                app.set_row_menu_rows(s.rows.clone().into());
                s.warm = Some(facts.names_only(Request::new(Purpose::Inside, folder)));
                #[cfg(test)]
                {
                    s.warm_asked += 1;
                }
            }
            if let Some(t) = s.warm.as_mut() {
                let (id, answers) = (t.id(), t.drain());
                let done = !t.pending();
                for a in answers.into_iter().filter(|a| a.ticket == id) {
                    if let Fact::Names(folders) = a.fact {
                        s.names(app, &folders);
                    }
                }
                if done {
                    // Answered (or it cannot be listed): not asked again while the pointer rests there.
                    s.warm = None;
                    s.named = true;
                }
            }
            return;
        }
        s.warm = None;
        s.rest = None;
        if s.ticket.is_none() {
            app.set_row_menu_rows(s.rows.clone().into());
            s.ticket = Some(facts.request(Request { covers: 1, ..Request::new(Purpose::Inside, folder) }));
            s.aimed = false;
            s.view = 0..0;
        }
        let (id, answers) = match s.ticket.as_mut() {
            Some(t) => (t.id(), t.drain()),
            None => return,
        };
        let mut named = false;
        for a in answers.into_iter().filter(|a| a.ticket == id) {
            named |= matches!(a.fact, Fact::Names(_));
            s.apply(app, a.fact);
        }
        // The rows near the view, where the menu's scroll or the window's height moved them.
        let window_h = app.window().size().height as f32 / app.window().scale_factor();
        let moved = near_view(s.all.len(), app.get_row_menu_open_at(), app.get_row_menu_scroll(), window_h) != s.shown;
        if moved {
            s.show(app);
        }
        // Once the names are known, and whenever the rows a person sees change: the rows the menu's body draws
        // ([`in_view`], not the few more the window holds beyond them) are the ones a person looks at, and the folder
        // facts service works on them before every row that is not in view (`Ticket::view`). The others follow,
        // nearest first: at the opening from the marked row (the menu opens on that row; with the marked row first in
        // its list, or no marked row, from the top down, the order the rows were asked in), then from the middle of
        // the rows in view.
        let open_at = app.get_row_menu_open_at();
        let body_h = match app.get_row_menu_view_h() {
            h if h > 0.0 => h,
            _ => window_h, // before the menu's first frame has said its height: at most the window's
        };
        let view = in_view(s.lines.len(), open_at, app.get_row_menu_scroll(), body_h, app.global::<ui::Theme>().get_menu_gap());
        if !s.lines.is_empty() && ((named && !s.aimed) || (view != s.view && s.aimed)) {
            let middle = if s.aimed { (view.start + view.end) / 2 } else { usize::try_from(open_at).unwrap_or(0) };
            s.aimed = true;
            s.view = view.clone();
            let order = nearest_first(s.lines.len(), middle.min(s.lines.len() - 1));
            let path = |i: &usize| s.lines[*i].path.clone();
            let in_view: Vec<PathBuf> = order.iter().filter(|i| view.contains(i)).map(path).collect();
            let beyond: Vec<PathBuf> = order.iter().map(path).collect();
            if let Some(t) = s.ticket.as_mut() {
                t.view(&in_view, &beyond);
            }
        }
    });
    now
}

/// THE WINDOW SWITCHED ITS MENU (`row-menu-switched`, called by its `row-menu` handler in the same event that set
/// `row-menu-path` and opened the menu): when the menu's folder is another one than the rows are inside, the rows are
/// emptied now, with the marked row's place, so the menu never shows a row of another folder, nor opens one on a click,
/// until the next tick asks for its own.
pub(crate) fn follow(app: &ui::MainWindow) {
    let Some(want) = path_of(app.get_row_menu_path()) else { return };
    STATE.with(|s| {
        // never borrowed across a call into the window that could come back here; a tick under way decides itself
        if let Ok(mut s) = s.try_borrow_mut() {
            s.switch(app, &want);
        }
    });
}

/// Connects the window's `row-menu-switched` to [`follow`].
pub(crate) fn wire(app: &ui::MainWindow) {
    let aw = app.as_weak();
    app.on_row_menu_switched(move || {
        let _t = crate::late_frames::callback("folder_menu_switch");
        if let Some(app) = aw.upgrade() {
            follow(&app);
        }
    });
}

/// Whether a request still has work or answers, or a rest is being timed: the tick stays at its full rate for it.
pub(crate) fn pending() -> bool {
    STATE.with(|s| {
        s.try_borrow().is_ok_and(|s| {
            [&s.ticket, &s.warm].into_iter().any(|t| t.as_ref().is_some_and(Ticket::pending))
                || (s.rest.is_some() && !s.named && s.warm.is_none())
        })
    })
}

/// Whether a menu's request is live (the tests: a closed menu's request is cancelled).
#[cfg(test)]
pub(crate) fn asking() -> bool {
    STATE.with(|s| s.borrow().ticket.is_some())
}

/// The names-only requests made for a folder the pointer rested on, and whether one is live now (the tests).
#[cfg(test)]
pub(crate) fn warming() -> (usize, bool) {
    STATE.with(|s| {
        let s = s.borrow();
        (s.warm_asked, s.warm.is_some())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder_facts::Counts;

    #[test]
    fn the_rows_in_view_are_the_rows_the_menus_body_draws() {
        // Ten rows' height of body (above the action rows) at the new glass's 2 px gap, in a menu of 150 folders.
        // Falsifier: `in_view` answers the rows the window holds (`near_view`).
        let (body_h, gap) = (10.0 * PITCH, 2.0);
        assert_eq!(in_view(150, 3, 0.0, body_h, gap), 0..10, "at the top");
        assert_eq!(in_view(150, 3, 20.0 * PITCH, body_h, gap), 20..30, "scrolled twenty rows down");
        assert_eq!(in_view(150, 3, 20.0 * PITCH + 10.0, body_h, gap), 20..31, "a row cut at each edge is seen");
        // Before the menu has said where it stands: where its body stands at the opening.
        assert_eq!(in_view(150, -1, -1.0, body_h, gap), 0..10, "no open row: the top");
        assert_eq!(in_view(150, 0, -1.0, body_h, gap), 0..10, "the open folder first in its list: the top");
        let around = in_view(150, 75, -1.0, body_h, gap);
        assert!(around.contains(&75) && around.len() <= 11, "the open folder's row in the middle: {around:?}");
        assert_eq!(in_view(150, 149, -1.0, body_h, gap), 140..150, "held at the list's end");
        assert_eq!(in_view(4, 2, -1.0, body_h, gap), 0..4, "a short list: all of it");
        // The window holds more than the body draws.
        assert!(near_view(150, 3, 0.0, 30.0 * PITCH).len() > in_view(150, 3, 0.0, body_h, gap).len());
    }

    #[test]
    fn photos_all_online_only_follows_the_menu_lines_counts_independently_of_its_cover() {
        let app = crate::test_rig::boot_photo(1000.0, 700.0);
        let folder = Folder {
            name: "day".into(), path: PathBuf::from("day"), own: Own::Ordinary, readable: true, cloud: false,
        };
        let mut state = State::default();
        state.names(&app, std::slice::from_ref(&folder));
        let counts = |online_only| Fact::Counts {
            folder: folder.path.clone(),
            counts: Counts {
                photos: 2, online_only, with_raw: 0, finished_only: 2,
                folders: 0, own_folders: 0, children: [].into(),
            },
        };
        state.apply(&app, counts(2));
        state.names(&app, std::slice::from_ref(&folder));
        assert!(state.lines[0].photos_all_online_only);
        assert!(!state.rows.row_data(0).unwrap().cloud);
        state.apply(&app, Fact::Cover { folder: folder.path.clone(), slot: 0, result: Cover::CloudOnly });
        state.apply(&app, counts(1));
        assert!(!state.lines[0].photos_all_online_only);
        assert!(state.rows.row_data(0).unwrap().cloud);
    }
}

// lag12 (2 December 2026): a fact that changes nothing the row shows writes nothing.
#[cfg(test)]
#[path = "row_menu_repeat_tests.rs"]
mod repeat;

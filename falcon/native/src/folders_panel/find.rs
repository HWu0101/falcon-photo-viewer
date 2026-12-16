//! THE FOLDERS PANEL'S SEARCH LIST, ON THE SCREEN ("Go to folder"; the owner, 30 November 2026: "A2 with its different
//! states approved"; the boards: page "Design decisions", section `1636:364`, numbers in
//! `NOTES-go-to-folder-round-3.md`). The search itself is `folder_search.rs`, reached through the panel's calls
//! (`folders_panel::search`); the field and the rows are drawn by folders_panel.slint (`TextField`, `FolderFindRow`).
//! This file stands between them: once a frame, after the panel's own tick ([`frame`]), it asks what the search shows
//! and writes the rows NEAR THE VIEW into the window. It lists no folder and waits for nothing: typing goes to the
//! search at once (`wire`, folders_panel.rs) and the list follows on the next frame from what has arrived.
//!
//! - WHAT THE LIST SHOWS ([`Shown`], the window's `folders-find-view`): the tree (the search is not in use), the pinned
//!   folders under the heading "Pinned", the folders found, or the words "No folder named …" (only when the search
//!   says so: never while it is still looking).
//! - THE PINNED LIST UNDER THE TREE (the owner, 1 December 2026: "a pinned list under a dividing line under current
//!   folders, so that the pinned list is always accessible"): while the tree shows and a folder is pinned, the same
//!   rows are written under the tree's last row ([`tail_plan`]): a dividing line, the heading "Pinned" and the pinned
//!   folders, in the tree's own scrolling view (they scroll with it), each at its place under the tree's height. The
//!   scroll place stays the tree's. With no folder open the list "Pinned" is the whole list, as before, without a line.
//! - WHERE THE ROWS STAND ([`plan`]: a pure function, so the tests check the numbers): a folder's row is 60 px; the
//!   heading "Pinned" takes 32 px above the pinned folders (none where nothing is pinned), its words centred in them;
//!   the dividing line under the tree takes 9 px (the line 8 px under its top, the heading's row directly under it,
//!   so the heading has the same space above it, to the line, as under it, to the first folder); the words "No folder named
//!   …" take 34 px; the button "Search folders next to …" is the tree's own button row (40 px) after the last folder
//!   and under those words, while the search can reach further out; never on the pinned list.
//! - ONLY THE ROWS NEAR THE VIEW ([`in_view`]) are asked from the search and written, each at its own place in the
//!   whole list (`FindLine.y`), with the list's whole height beside them (`folders-find-content-h`): a list of
//!   thousands of folders costs what its eighteen rows near the view cost.
//! - SCROLLING WRITES ONLY THE ROWS THAT COME INTO VIEW (the rule `folder_grid.rs` states for its tiles): the window
//!   holds a FIXED number of folder rows for a view's height ([`slots`]), folder `i` always in slot `i % n`
//!   (a row carries its own place, so the model's order does not matter), then the heading, the words and the button.
//!   The model is made again only when that number or those parts change; a scroll step of one row writes one row.
//! - ONE SCROLL PLACE: the tree and this list share the panel's one scrolling view. Entering the list keeps the tree's
//!   place and starts at the top; leaving it, the tree takes its place back itself, inside its current end
//!   ([`kept_tree_place`], `Panel::show_tree`; a tree that was just given another open folder starts from its top
//!   and brings that folder into view). A new text starts at the top; Up and Down
//!   bring the keyboard's row into view; rows that arrive later never move the view. While the tree shows, the scroll
//!   place is the tree's to decide (`TreePanel::view`, against the tree's and the pinned list's height together,
//!   [`tree_and_tail_height`]): the pinned list under the tree only reads it.
//! - A ROW'S WORDS: its name in three runs around the typed part ([`runs`]); its parent folder's path as its folders'
//!   names with "  ›  " between them, cut at its START to the room it has ([`cut_start`], measured by Slint at the
//!   path's own font: [`Widths`]); its count ([`count_words`]: the photos, or "N folders" for a folder with none of
//!   its own; never a thousands comma).

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};

use super::{own_code, pixels_key, search, BUTTON_PITCH, MARKS_W, TOP_PAD};
use crate::folder_facts::Cover;
use crate::folder_search::{ResultRow, View};
use crate::row_menu::thin;
use crate::ui;

/// A folder's row in the list (the boards' rows: the tree's own are 54).
pub(crate) const RESULT_PITCH: f32 = 60.0;
/// The heading "Pinned": the tree's name-only row's height (the owner, 1 December 2026: "it should not use this
/// unusual tiny font, just use normal text size"), its words in the row names' size centred in it.
pub(crate) const HEADING_PITCH: f32 = super::NAME_PITCH;
/// The words "No folder named …": 10 px above them (the boards'), their line, and as much under it.
pub(crate) const MESSAGE_PITCH: f32 = 34.0;
/// Between two folders of a path.
pub(crate) const SEP: &str = "  ›  ";
/// The dividing line between the tree and the pinned list under it: 8 px, then the line. The heading's row follows
/// directly, so its centred words stand evenly between the line and the first folder.
pub(crate) const LINE_PITCH: f32 = 9.0;
/// A row's name and path start here; its count ends at `FACTS_RIGHT`, 6 px before the row's pin button (28 px wide,
/// ending at x 476); the path ends `PATH_GAP` before the count (all in the panel's x, as folders_panel.slint's `FolderFindRow`
/// draws them).
const NAME_X: f32 = 100.0;
const FACTS_RIGHT: f32 = 442.0;
const PATH_GAP: f32 = 12.0;
/// Rows written beyond each end of the view, so a scroll step shows rows that are already there.
const MARGIN: usize = 2;

/// What the panel's list shows (`folders-find-view`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Shown {
    #[default]
    Tree = 0,
    Pinned = 1,
    Results = 2,
    Nothing = 3,
}

impl Shown {
    pub(crate) fn of(view: &View) -> Self {
        match view {
            View::Tree => Shown::Tree,
            View::Pinned => Shown::Pinned,
            View::Results { .. } => Shown::Results,
            View::NothingFound { .. } => Shown::Nothing,
        }
    }
}

/// What a row draws (`FindLine.shape`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    Folder = 0,
    Heading = 1,
    Message = 2,
    Button = 3,
    /// A slot of the window with no folder in it yet (the search gave fewer rows than asked): draws nothing.
    Empty = 4,
    /// The dividing line between the tree and the pinned list under it.
    Line = 5,
}

/// Where the list's parts stand, in the list's own y: the dividing line (`line`: its row's top; only under the tree),
/// the heading (`heading_y`) and the message (at y 0) where each shows, the first folder's top, the button's row and
/// the whole height.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct Plan {
    pub(crate) line: Option<f32>,
    pub(crate) heading_y: f32,
    pub(crate) heading: bool,
    pub(crate) message: bool,
    pub(crate) rows_top: f32,
    pub(crate) button_y: Option<f32>,
    pub(crate) content_h: f32,
}

/// The list's plan for `total` folders; `widen`: the search can reach one level further out.
pub(crate) fn plan(shown: Shown, total: usize, widen: bool) -> Plan {
    let rows = total as f32 * RESULT_PITCH;
    match shown {
        Shown::Tree => Plan::default(),
        Shown::Pinned => {
            let heading = total > 0;
            let rows_top = if heading { HEADING_PITCH } else { 0.0 };
            Plan { heading, rows_top, content_h: rows_top + rows, ..Plan::default() }
        }
        Shown::Results | Shown::Nothing => {
            let message = shown == Shown::Nothing;
            let rows_top = if message { MESSAGE_PITCH } else { 0.0 };
            let end = rows_top + rows;
            Plan {
                message,
                rows_top,
                button_y: widen.then_some(end),
                content_h: end + if widen { BUTTON_PITCH + TOP_PAD } else { 0.0 },
                ..Plan::default()
            }
        }
    }
}

/// The pinned list under a tree `tree_h` tall, for `total` pinned folders: the dividing line's row, the heading, the
/// folders, and the tree's own room under the last one. `content_h` is the tree's and the list's together. Nothing
/// where no folder is pinned.
pub(crate) fn tail_plan(total: usize, tree_h: f32) -> Plan {
    if total == 0 {
        return Plan::default();
    }
    let heading_y = tree_h + LINE_PITCH;
    let rows_top = heading_y + HEADING_PITCH;
    Plan {
        line: Some(tree_h),
        heading_y,
        heading: true,
        rows_top,
        content_h: rows_top + total as f32 * RESULT_PITCH + TOP_PAD,
        ..Plan::default()
    }
}

/// The height of what the panel's scrolling view holds while the tree shows: the tree, and the pinned list under it
/// where a folder is pinned ([`tail_plan`]). The tree decides its scroll place against it in the step that picks its
/// rows (`TreePanel::view`).
pub(super) fn tree_and_tail_height(tree_h: f32, pinned: usize) -> f32 {
    if pinned == 0 { tree_h } else { tail_plan(pinned, tree_h).content_h }
}

/// How many folder rows the window holds for a view `view_h` tall: the most it can show (one more than fit, for a
/// view that stands between two rows) and [`MARGIN`] more each way; all of them where the list is shorter. It depends
/// on the view's height and the list's length only, never on the scroll place.
pub(crate) fn slots(total: usize, view_h: f32) -> usize {
    if total == 0 || view_h <= 0.0 {
        return 0;
    }
    ((view_h / RESULT_PITCH).ceil() as usize + 1 + 2 * MARGIN).min(total)
}

/// The folders to write for a view `view_h` tall scrolled by `scroll`: always [`slots`] of them, from [`MARGIN`]
/// above the first one in view (held inside the list at both ends).
pub(crate) fn in_view(plan: &Plan, total: usize, scroll: f32, view_h: f32) -> Range<usize> {
    let n = slots(total, view_h);
    let first = ((scroll - plan.rows_top) / RESULT_PITCH).floor().max(0.0) as usize;
    let first = first.saturating_sub(MARGIN).min(total - n);
    first..first + n
}

/// The pinned folders to write under the tree: none while the list's first row lies further under the view than the
/// rows written beyond its end ([`MARGIN`]), so a pinned folder is read only when the person comes near it.
pub(crate) fn tail_in_view(plan: &Plan, total: usize, scroll: f32, view_h: f32) -> Range<usize> {
    if total == 0 || view_h <= 0.0 || plan.rows_top > scroll + view_h + MARGIN as f32 * RESULT_PITCH {
        return 0..0;
    }
    in_view(plan, total, scroll, view_h)
}

/// The scroll place that shows row `index` of a list planned by `plan` (the first row: the list's top, so its heading
/// shows too); `scroll` itself where the row is in view already.
pub(crate) fn scroll_to(plan: &Plan, index: usize, scroll: f32, view_h: f32) -> f32 {
    let y = plan.rows_top + index as f32 * RESULT_PITCH;
    let top = if index == 0 { 0.0 } else { y };
    if top < scroll {
        top
    } else if y + RESULT_PITCH > scroll + view_h {
        y + RESULT_PITCH - view_h
    } else {
        scroll
    }
}

/// A name in three runs: before the typed part, the typed part, after it (`emphasis`: characters of the name).
pub(crate) fn runs(name: &str, emphasis: Option<&Range<usize>>) -> (String, String, String) {
    let Some(e) = emphasis.filter(|e| e.start < e.end) else { return (name.to_owned(), String::new(), String::new()) };
    let at = |n: usize| name.char_indices().nth(n).map_or(name.len(), |(i, _)| i);
    let (a, b) = (at(e.start), at(e.end));
    (name[..a].to_owned(), name[a..b].to_owned(), name[b..].to_owned())
}

/// A path as its folders' names, the drive with its own separator first ("D:\", "Photos", "2026").
pub(crate) fn path_parts(path: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for c in Path::new(path).components() {
        match c {
            Component::Prefix(p) => parts.push(p.as_os_str().to_string_lossy().into_owned()),
            Component::RootDir => match parts.last_mut() {
                Some(drive) => drive.push(std::path::MAIN_SEPARATOR),
                None => parts.push(std::path::MAIN_SEPARATOR.to_string()),
            },
            Component::Normal(n) => parts.push(n.to_string_lossy().into_owned()),
            Component::CurDir | Component::ParentDir => {}
        }
    }
    parts
}

/// A path's words in `room` px: all of it where it fits; else "…" and as many of its LAST folders as fit (the folder
/// nearest the result always stays, so the row's own cut at the end is the last resort for one very long name).
pub(crate) fn cut_start(parts: &[String], room: f32, mut measure: impl FnMut(&str) -> f32) -> String {
    let whole = parts.join(SEP);
    if parts.len() < 2 || measure(&whole) <= room {
        return whole;
    }
    for from in 1..parts.len() {
        let words = format!("…{SEP}{}", parts[from..].join(SEP));
        if from + 1 == parts.len() || measure(&words) <= room {
            return words;
        }
    }
    whole
}

/// A row's count: its own photos; for a folder with none of its own, its folders ("12 folders", the start screen's
/// card words); nothing while neither is known, and for a folder that is not connected (the row says that instead).
pub(crate) fn count_words(row: &ResultRow) -> String {
    if row.not_connected {
        return String::new();
    }
    match (row.photos, row.folders) {
        (Some(n), _) if n > 0 => n.to_string(),
        (Some(0), Some(m)) if m > 0 => crate::front_page_view::count_words(crate::front_page_view::Look::Folders, 0, m),
        _ => String::new(),
    }
}

/// Whether a row shows its marks bar: a folder with photos of its own (plain until its marks arrive), and, as the
/// boards draw them, a folder only in the cloud and one that is not connected.
pub(crate) fn has_bar(row: &ResultRow) -> bool {
    row.not_connected || row.folder.cloud || row.photos.is_some_and(|n| n > 0)
}

/// Widths measured by Slint at the path's font (`fp-measure`, main_window.slint: `Theme.font-sm`), by their words and
/// weight, for one scale and font size; emptied when either changes, and when it holds [`KEPT_WIDTHS`].
#[derive(Default)]
struct Widths {
    at: (u32, u32),
    by_words: HashMap<(String, i32), f32>,
}

const KEPT_WIDTHS: usize = 512;

#[cfg(test)]
thread_local! {
    /// The rows' words, counted for the measurement: the widths asked for, the widths Slint measured (the others
    /// were kept), and the time the rows' words took in all (a row's count, its path's parts and the path's cut).
    static WORDS: std::cell::Cell<(usize, usize, std::time::Duration)> = const { std::cell::Cell::new((0, 0, std::time::Duration::ZERO)) };
}

/// What the rows' words cost since the program started: widths asked for, widths Slint measured, and the time.
#[cfg(test)]
pub(super) fn measured() -> (usize, usize, std::time::Duration) {
    WORDS.with(std::cell::Cell::get)
}

#[cfg(test)]
fn count_words_work(asked: usize, measured: usize, took: std::time::Duration) {
    WORDS.with(|w| {
        let (a, m, t) = w.get();
        w.set((a + asked, m + measured, t + took));
    });
}

impl Widths {
    fn measure(&mut self, app: &ui::MainWindow, words: &str, weight: i32) -> f32 {
        if words.is_empty() {
            return 0.0;
        }
        let at = (app.window().scale_factor().to_bits(), app.global::<ui::Theme>().get_font_sm().to_bits());
        if self.at != at || self.by_words.len() >= KEPT_WIDTHS {
            self.at = at;
            self.by_words.clear();
        }
        #[cfg(test)]
        count_words_work(1, 0, std::time::Duration::ZERO);
        if let Some(w) = self.by_words.get(&(words.to_owned(), weight)) {
            return *w;
        }
        #[cfg(test)]
        count_words_work(0, 1, std::time::Duration::ZERO);
        app.set_fp_measure(words.into());
        app.set_fp_measure_weight(weight);
        let w = app.get_fp_measure_w();
        if w > 0.0 {
            self.by_words.insert((words.to_owned(), weight), w);
        }
        w
    }
}

/// Everything a row draws, in plain values: a row is written again only when this changed.
#[derive(Clone, Debug, PartialEq)]
struct Sig {
    shape: Shape,
    index: i32,
    y: u32,
    path: PathBuf,
    name: (String, String, String),
    parent: String,
    count: String,
    open: bool,
    readable: bool,
    away: bool,
    bar: bool,
    cloud: bool,
    only_folders: bool,
    pinned: bool,
    marks: Option<(usize, usize)>,
    picture: usize,
    words: String,
}

impl Sig {
    fn plain(shape: Shape, y: f32, words: String) -> Self {
        Sig {
            shape,
            index: -1,
            y: y.to_bits(),
            path: PathBuf::new(),
            name: Default::default(),
            parent: String::new(),
            count: String::new(),
            open: false,
            readable: false,
            away: false,
            bar: false,
            cloud: false,
            only_folders: false,
            pinned: false,
            marks: None,
            picture: 0,
            words,
        }
    }
}

/// A folder's row as the search gave it, with its picture's pixels (None: no picture to draw).
type Drawn<'a> = (&'a ResultRow, Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>);

fn height(shape: Shape) -> f32 {
    match shape {
        Shape::Folder => RESULT_PITCH,
        Shape::Heading => HEADING_PITCH,
        Shape::Message => MESSAGE_PITCH,
        Shape::Button => BUTTON_PITCH,
        Shape::Empty => 0.0,
        Shape::Line => LINE_PITCH,
    }
}

#[derive(Default)]
struct Find {
    shown: Shown,
    /// The tree's scroll place (`folders-panel-scroll`), kept while the list shows.
    tree_scroll: f32,
    /// The text the list was last written for: another text starts at the list's top.
    text: String,
    /// Up or Down was pressed since the last frame: the keyboard's row is brought into view.
    stepped: bool,
    rows: Option<Rc<VecModel<ui::FindLine>>>,
    sigs: Vec<Sig>,
    /// The pictures made for the rows, by folder, with the pixels they were made from.
    images: HashMap<PathBuf, (usize, Image)>,
    content_h: f32,
    lit: i32,
    widths: Widths,
}

thread_local! {
    static FIND: RefCell<Find> = RefCell::new(Find { lit: -1, ..Default::default() });
    /// What was written into the window's rows, for the tests: (times the whole model was made again, rows written
    /// in place).
    #[cfg(test)]
    pub(super) static WRITES: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// Whether the panel's list shows the search's rows (as of the last frame): the tree does not read the shared scroll
/// place then.
pub(super) fn listing() -> bool {
    FIND.with(|f| f.try_borrow().is_ok_and(|f| f.shown != Shown::Tree))
}

/// The tree's scroll place kept for it while the list has the view (none while the tree has it), as a distance down
/// the tree. In the tick in which the list leaves the view the tree takes it back from here, inside its current end
/// (`Panel::show_tree`, before [`frame`]).
pub(super) fn kept_tree_place() -> Option<f32> {
    FIND.with(|f| f.try_borrow().ok().filter(|f| f.shown != Shown::Tree).map(|f| -f.tree_scroll))
}

/// Up or Down moved the keyboard's row: the next frame brings it into view.
pub(super) fn stepped() {
    FIND.with(|f| {
        if let Ok(mut f) = f.try_borrow_mut() {
            f.stepped = true;
        }
    });
}

/// Once a frame, after the panel's tick: the list follows the search.
pub(super) fn frame(app: &ui::MainWindow) {
    FIND.with(|cell| {
        let Ok(mut find) = cell.try_borrow_mut() else { return };
        match search::status() {
            Some(status) => find.sync(app, &status),
            None => find.close(app),
        }
    });
}

impl Find {
    /// The panel closed: nothing of the list stays in the window.
    fn close(&mut self, app: &ui::MainWindow) {
        if self.shown != Shown::Tree {
            app.set_folders_panel_scroll(0.0);
            app.set_folders_find_view(0);
        }
        self.clear(app);
        self.shown = Shown::Tree;
        self.tree_scroll = 0.0;
        self.text.clear();
        self.stepped = false;
    }

    fn clear(&mut self, app: &ui::MainWindow) {
        if self.rows.take().is_some() {
            app.set_folders_find_rows(ModelRc::default());
        }
        self.sigs.clear();
        self.images.clear();
        if self.content_h != 0.0 {
            self.content_h = 0.0;
            app.set_folders_find_content_h(0.0);
        }
        if self.lit != -1 {
            self.lit = -1;
            app.set_folders_find_lit(-1);
        }
    }

    fn sync(&mut self, app: &ui::MainWindow, status: &search::Status) {
        let shown = Shown::of(&status.view);
        if shown != self.shown {
            if self.shown == Shown::Tree {
                self.tree_scroll = app.get_folders_panel_scroll();
                app.set_folders_panel_scroll(0.0);
            } else if shown == Shown::Tree {
                // The tree took its place back earlier in this tick, inside its current end (`Panel::show_tree`).
                // Without a tree only the pinned list is left: from its top.
                if super::tree_height().is_none() {
                    app.set_folders_panel_scroll(0.0);
                }
            } else {
                app.set_folders_panel_scroll(0.0);
            }
            self.shown = shown;
            app.set_folders_find_view(shown as i32);
        }
        // Under the tree: the pinned list, at the tree's height (none without a tree or a pinned folder).
        let tail = shown == Shown::Tree;
        let tree_h = if tail { super::tree_height().filter(|_| status.total > 0) } else { None };
        if tail {
            self.text.clear();
            self.stepped = false;
            if tree_h.is_none() {
                if self.rows.is_some() {
                    search::rows(0..0); // the list left the view: its reads end
                }
                self.clear(app);
                return;
            }
        } else if status.text != self.text {
            self.text.clone_from(&status.text);
            app.set_folders_panel_scroll(0.0);
        }
        let plan = match tree_h {
            Some(h) => tail_plan(status.total, h),
            None => plan(shown, status.total, status.can_widen && status.button_folder.is_some()),
        };
        let view_h = app.get_folders_panel_view_h();
        let at = -app.get_folders_panel_scroll();
        let mut scroll = at;
        // The scroll place under the tree is the tree's own: this list only reads it. The tree has brought it back
        // inside the tree and this list together earlier in this tick (`TreePanel::view`: a folder unpinned at the
        // list's end, or the last one, leaves no empty band).
        if !tail {
            if std::mem::take(&mut self.stepped) && view_h > 0.0 {
                if let Some(i) = status.highlighted {
                    scroll = scroll_to(&plan, i, scroll, view_h);
                }
            }
            scroll = scroll.min((plan.content_h - view_h).max(0.0)).max(0.0);
            if scroll != at {
                app.set_folders_panel_scroll(-scroll);
            }
        }

        let range = if tail { tail_in_view(&plan, status.total, scroll, view_h) } else { in_view(&plan, status.total, scroll, view_h) };
        let found = search::rows(range.clone());
        let slots = (MARKS_W * app.window().scale_factor()).ceil().max(1.0) as usize;
        let away_w = if found.iter().any(|r| r.not_connected) {
            crate::title_row::measure_at(app, &tr_format!("not connected"), 500)
        } else {
            0.0
        };
        // The folders in their slots (`index % n`), then the heading, the words and the button.
        let n = range.len();
        let mut lines: Vec<(Sig, Option<Drawn<'_>>)> = (0..n).map(|_| (Sig::plain(Shape::Empty, 0.0, String::new()), None)).collect();
        if let Some(y) = plan.line {
            lines.push((Sig::plain(Shape::Line, y, String::new()), None));
        }
        if plan.heading {
            lines.push((Sig::plain(Shape::Heading, plan.heading_y, tr_format!("Pinned")), None));
        }
        if plan.message {
            let words = tr_format!("No folder named “{name}”", name = status.text.trim());
            lines.push((Sig::plain(Shape::Message, 0.0, words), None));
        }
        for (i, row) in found.iter().enumerate() {
            let index = range.start + i;
            #[cfg(test)]
            let words_from = std::time::Instant::now();
            let count = count_words(row);
            let facts_w = if row.not_connected { away_w } else { self.widths.measure(app, &count, 600) };
            let room = FACTS_RIGHT - facts_w - PATH_GAP - NAME_X;
            let parent = cut_start(&path_parts(&row.parent), room, |words| self.widths.measure(app, words, 0));
            #[cfg(test)]
            count_words_work(0, 0, words_from.elapsed());
            // The row's own picture; before its read has answered, the thumbnail the panel kept for the folder
            // (`folder_thumbs.rs`), so a row that was shown before shows its picture at once. Both count as a use of
            // the kept thumbnail (`get`). A folder that is not connected or cannot be read draws the empty well.
            let pixels = match &row.cover {
                Some(Cover::Picture(_)) | None if !row.not_connected && row.folder.readable => {
                    crate::folder_thumbs::get(&row.folder.path).or_else(|| match &row.cover {
                        Some(Cover::Picture(px)) => Some(px.clone()),
                        _ => None,
                    })
                }
                _ => None,
            };
            let bar = has_bar(row);
            let sig = Sig {
                shape: Shape::Folder,
                index: i32::try_from(index).unwrap_or(i32::MAX),
                y: (plan.rows_top + index as f32 * RESULT_PITCH).to_bits(),
                path: row.folder.path.clone(),
                name: runs(&row.folder.name, row.emphasis.as_ref()),
                parent,
                count,
                open: row.is_open,
                readable: row.folder.readable,
                away: row.not_connected,
                bar,
                cloud: pixels.is_none() && (row.folder.cloud || matches!(row.cover, Some(Cover::CloudOnly))),
                only_folders: !row.not_connected
                    && !row.folder.cloud
                    && row.folder.readable
                    && row.photos == Some(0)
                    && row.folders.is_some_and(|n| n > 0),
                pinned: row.pinned,
                marks: row.marks.as_ref().filter(|_| bar).map(|m| (m.positions.as_ptr() as usize, m.positions.len())),
                picture: pixels.as_ref().map_or(0, pixels_key),
                words: String::new(),
            };
            lines[index % n] = (sig, Some((row, pixels)));
        }
        if let Some(y) = plan.button_y {
            let name = status.button_folder.as_deref().unwrap_or_default();
            lines.push((Sig::plain(Shape::Button, y, tr_format!("Search folders next to {name}", name = name)), None));
        }

        // Another number of rows, or other parts beside the folders: the model is made again. Otherwise only the rows
        // whose drawing changed are written, in place.
        let parts = |sigs: &[Sig]| sigs.iter().map(|s| s.shape).filter(|s| !matches!(s, Shape::Folder | Shape::Empty)).collect::<Vec<_>>();
        let now: Vec<Shape> = lines.iter().map(|(s, _)| s.shape).filter(|s| !matches!(s, Shape::Folder | Shape::Empty)).collect();
        let structure = self.rows.is_none() || self.sigs.len() != lines.len() || parts(&self.sigs) != now;
        let mut kept = HashMap::new();
        let mut all = Vec::new();
        let mut sigs = Vec::with_capacity(lines.len());
        for (i, (sig, folder)) in lines.into_iter().enumerate() {
            let changed = structure || self.sigs.get(i) != Some(&sig);
            let mut picture = Image::default();
            if let Some((_, Some(px))) = &folder {
                picture = match self.images.get(&sig.path) {
                    Some((key, image)) if *key == sig.picture => image.clone(),
                    _ => Image::from_rgba8(px.clone()),
                };
                kept.insert(sig.path.clone(), (sig.picture, picture.clone()));
            }
            if changed {
                let line = find_line(&sig, folder.map(|(row, _)| row), picture, slots);
                match (&self.rows, structure) {
                    (Some(rows), false) => {
                        rows.set_row_data(i, line);
                        #[cfg(test)]
                        WRITES.with(|w| w.set((w.get().0, w.get().1 + 1)));
                    }
                    _ => all.push(line),
                }
            }
            sigs.push(sig);
        }
        if structure {
            #[cfg(test)]
            WRITES.with(|w| w.set((w.get().0 + 1, w.get().1)));
            match &self.rows {
                Some(rows) => rows.set_vec(all),
                None => {
                    let rows = Rc::new(VecModel::from(all));
                    app.set_folders_find_rows(ModelRc::from(rows.clone()));
                    self.rows = Some(rows);
                }
            }
        }
        self.sigs = sigs;
        self.images = kept;
        if self.content_h != plan.content_h {
            self.content_h = plan.content_h;
            app.set_folders_find_content_h(plan.content_h);
        }
        // The keyboard's row shows only while the field has the keyboard (the search keeps its row at rest).
        let lit = status.highlighted.filter(|_| status.active).and_then(|i| i32::try_from(i).ok()).unwrap_or(-1);
        if self.lit != lit {
            self.lit = lit;
            app.set_folders_find_lit(lit);
        }
    }
}

fn find_line(sig: &Sig, row: Option<&ResultRow>, picture: Image, slots: usize) -> ui::FindLine {
    let marks = row.and_then(|r| r.marks.as_ref()).filter(|_| sig.marks.is_some());
    ui::FindLine {
        line: ui::FolderLine {
            name: row.map(|r| r.folder.name.as_str()).unwrap_or_default().into(),
            path: sig.path.display().to_string().into(),
            open: sig.open,
            readable: sig.readable,
            own: row.map_or(0, |r| own_code(r.folder.own)),
            marks: ModelRc::new(VecModel::from(marks.map(|m| thin(&m.positions, slots)).unwrap_or_default())),
            picks: marks.map_or(0, |m| i32::try_from(m.picks).unwrap_or(i32::MAX)),
            rejects: marks.map_or(0, |m| i32::try_from(m.rejects).unwrap_or(i32::MAX)),
            thumb_valid: sig.picture != 0,
            thumb: picture,
            cloud: sig.cloud,
            only_folders: sig.only_folders,
            ..Default::default()
        },
        shape: sig.shape as i32,
        index: sig.index,
        y: f32::from_bits(sig.y),
        h: height(sig.shape),
        before: sig.name.0.as_str().into(),
        hit: sig.name.1.as_str().into(),
        after: sig.name.2.as_str().into(),
        parent: sig.parent.as_str().into(),
        count: sig.count.as_str().into(),
        away: sig.away,
        bar: sig.bar,
        pinned: sig.pinned,
        words: sig.words.as_str().into(),
    }
}

#[cfg(test)]
#[path = "../folders_find_tests.rs"]
mod tests;

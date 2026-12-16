//! THE FOLDERS PANEL, ON THE SCREEN (stage 6, 29 November 2026; `BRIEF-PANEL-the-folders-panel.md`; the owner's design
//! of 18 November 2026, frame B5 `1504:1876`: "yes this is the right design."). The panel (folders_panel.slint,
//! `FoldersPanel`) floats at the window's left under the title bar while `folders-panel-open` is on: a tree of folders
//! around the open folder, the reveal button "Show folders next to …", the switch "By folder | Merged" and the two open
//! buttons. This file keeps the panel's one [`Feeder`] (folder_tree.rs, which asks the folder facts service), works
//! out where every row stands ([`shape`], [`place`], [`layout`]: pure functions, so the tests check the numbers), and
//! writes the rows into the window. It lists no folder, counts no photo, reads no review file and decodes no picture
//! itself.
//!
//! - A PRESS IS ANSWERED IN ITS OWN PICTURE. The tick is a timer (16 ms, 125 ms while nothing moves), so the window can
//!   paint what a press changed in the window before any tick has run. Two presses therefore do their whole work in
//!   their own callbacks: an arrow's press ([`fold`]: the rows stand at their new places at once), and the panel's
//!   opening ([`opened`], called by the window's one opener of the panel: a panel opened again on the folder it was
//!   closed on has its rows at once, from the names it kept, [`Kept`]). The tick that follows finds nothing left to do
//!   for them.
//! - THE FEEDER: made when the panel shows with a folder open and dropped when it hides or the open folder goes away. The panel keeps its search across tree replacements. Its top at rest is ALWAYS two folders above the open folder, as drawn
//!   (the owner, 29 November 2026, "1a": the open folder's grandparent; where the drive ends sooner, the highest folder
//!   there is). When the person opens another folder while it shows, the tree stays and moves with them
//!   (`Feeder::set_open`); the open folder is the title bar row's active folder, compared name by name
//!   (`row_menu::same_folder`), and once the folders beside it are listed it is given to the feeder in the service's
//!   own spelling, so a path typed in other capitals is not drawn twice ([`TreePanel::respell`]).
//! - THE TICK ([`tick`], from the frame tick after the title bar's menu): drains the feeder and takes in what it says
//!   changed ([`TreePanel::settle`]). Only when the rows themselves changed (they came, went, moved, were named) is
//!   every row's place worked out again ([`layout`]: arithmetic, no row is made). It stays at its full rate while the
//!   feeder has work ([`pending`], in the tick's list of live work).
//! - A FACT COSTS ITS OWN ROW ([`TreePanel::touch`], [`TreePanel::redraw`]): a count, marks or a picture that arrives
//!   for one folder places that folder's row again where it stands and writes its slot, when it has one. No other row
//!   is looked at, however many folders the tree has; a folder outside the reach costs a look-up and is drawn from its
//!   facts when it comes near.
//! - ONLY THE ROWS NEAR THE VIEW ARE IN THE WINDOW ([`TreePanel::view`]; the rule the search's list and
//!   `folder_grid.rs` state for theirs): the window's model holds SLOTS, one for each row within [`REACH`] of the view,
//!   and a row keeps its slot for as long as it is near the view, whatever happens around it (a row carries its own
//!   place, so the model's order does not matter). A slot is written only when its row's drawing changed ([`Sig`]).
//!   So a fold or an unfold writes the rows whose place or drawing changed and mounts none; a scroll step writes the
//!   rows that come into reach; a tree of thousands of folders costs what its rows near the view cost. A slot whose
//!   row left draws nothing until it is given another. [`written`] counts the slots written (the tests' bound).
//! - WHAT IS ON SCREEN: the tree's scroll place and height (`folders-panel-scroll`, `folders-panel-view-h`, which the
//!   panel reports) give the rows in view, told to the feeder in reading order (`Feeder::set_on_screen`): their counts,
//!   marks and pictures come first. Nothing the person scrolls or browses waits for this: the rows are drawn from what
//!   arrived, the feeder works on the service's own workers.
//! - THE ARROWS (the owner, 1 December 2026: "every folder should show the fold/expand on hover and it becomes an
//!   independent hover, and clicking on it only does folding/unfolding, and does not change the current viewing
//!   folder"): [`arrow`] says which rows have one and when it shows; its press is [`fold`], which changes the tree
//!   only (`Feeder::toggle_fold`).
//! - THE OPEN FOLDER'S ROW IN VIEW (as the owner's "q1 d" for the title bar's menu, the same kind of list): while the
//!   tree is still arriving and the person has not scrolled it, a row of the open folder that lies outside the view is
//!   brought to the view's middle.
//! - ONE STEP DECIDES THE SCROLL PLACE AND PICKS THE ROWS ([`TreePanel::view`], run after the tree's and the search's
//!   ticks: [`Panel::show_tree`]): the place the person left it at (coming back from the search's list: the place
//!   kept for the tree), moved with the rows in view when folder names arrived late above them
//!   ([`TreePanel::refresh`]; never for a press: a click on a folder closes the list up and the button "Show folders
//!   next to …" pushes it down, as they always did), never past the end of the tree and the pinned list under it;
//!   the rows near that place are the ones written. Nothing else moves the scroll place while the tree shows.
//! - THE SEARCH ("Go to folder", 30 November 2026): the panel's field types into the panel's own search
//!   (`folder_search.rs`, the calls in [`search`], wired to the field in [`wire`]); while the search shows a list, the
//!   tree keeps arriving under it and [`find`] (folders_panel/find.rs) writes the list's rows into the window after
//!   each tick. The tree and the list share one scrolling view, so the tree does not read the scroll place while the
//!   list shows.
//! - THE PINS (the owner, 1 December 2026: "add a pin button to the right end of the folder and a pinned list under a
//!   dividing line under current folders"): every folder's row says whether its folder is pinned (`TreeLine.pinned`,
//!   from the pinned folders' list the tick is given, `Panel::pins`), for its pin button; the button's press is the
//!   window's own `pin-folder` / `unpin-folder` (the title bar's folder menu's action, `pinned_folders/screen.rs`).
//!   The pinned list under the tree is the search's list of pinned folders, written by [`find`] under the tree's
//!   height ([`tree_height`]).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};

use crate::folder_facts::{FolderFacts, Own};
use crate::folder_tree::{Feeder, Kind, Row, Seed, Slot};
use crate::pinned_folders::PinKeys;
use crate::row_menu::{same_folder, thin};
use crate::ui;

mod find;

/// The tree's room above its first row (the board's rows: the first chevron at y 14 of the tree, centred in a 32 px
/// row) and below its last.
pub(crate) const TOP_PAD: f32 = 5.0;
/// A row's height by its shape (the boards' pitches): a name-only row 32, a row with photos 54, the reveal button's
/// row 40 (its 30 px button 5 px from the row's top, as at rest under the open folder's last row).
pub(crate) const NAME_PITCH: f32 = 32.0;
pub(crate) const PHOTO_PITCH: f32 = 54.0;
pub(crate) const BUTTON_PITCH: f32 = 40.0;
/// One level's indentation (the boards' chevrons at x 20, 38, 56).
pub(crate) const INDENT: f32 = 18.0;
/// The marks bar's width under a folder's name (the board's progress line, 150 px).
pub(crate) const MARKS_W: f32 = 150.0;

/// What a row draws (`TreeLine.shape`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// The name only (a chevron before it on the way down to the open folder), 32 px.
    Name = 0,
    /// A thumbnail 48 x 32 and the name, with its count and marks bar once known, 54 px.
    Photos = 1,
    /// One of Falcon's own folders (Picks, Rejected, an export folder): its icon, the name and its count, 32 px.
    Own = 2,
    /// The reveal button "Show folders next to …", 40 px.
    Button = 3,
    /// A slot of the window with no row in it: draws nothing.
    Empty = 4,
}

/// A row's arrow (the chevron at its left): none, always shown, or shown only while the pointer is on the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arrow {
    None,
    Always,
    Pointed,
}

/// Where a row and its parts stand, in the panel's coordinates (x) and the tree's (y): its top and height, the
/// chevron's left edge (-1: none), the thumbnail's or the icon's left edge (-1: none), the name's left edge (the
/// button's left edge for the button), and the left edge of its highlight and of the wash under the pointer (6 px
/// before its first item; both end at x 480, 8 px inside the tree's block, where the markup ends them). `pointed`: the
/// chevron shows only while the pointer is on the row (it then stands before the wash, which starts at the row's
/// thumbnail or name as on a row without one).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct Place {
    pub(crate) y: f32,
    pub(crate) h: f32,
    pub(crate) chevron_x: f32,
    pub(crate) thumb_x: f32,
    pub(crate) name_x: f32,
    pub(crate) wash_x: f32,
    pub(crate) pointed: bool,
}

/// A row's shape. It is decided by where the row stands, never by a fact that arrives later, so a count or a
/// thumbnail never changes a row's height (the rows under it would jump).
/// - A folder listed among its parent's folders (`Row::listed`: beside the open folder, inside it, inside a folder the
///   person unfolded, at a revealed level) takes the thumbnail's shape at once, with the empty well until its picture
///   arrives (the board's "100CANON, not read yet"); a folder that holds only folders then shows the folders icon in
///   the well, an empty one keeps the well.
/// - A folder on the way down whose level is not revealed: its name only.
/// - An unreadable row, including a cloud directory: its name only. Opening is separate from drawing.
pub(crate) fn shape(row: &Row) -> Shape {
    match row.kind {
        Kind::Button => Shape::Button,
        Kind::OwnFolder => Shape::Own,
        Kind::Folder if !row.readable => Shape::Name,
        Kind::Folder if row.cloud || row.listed => Shape::Photos,
        Kind::Folder => Shape::Name,
    }
}

/// A row's arrow (the owner, 1 December 2026: "every folder should show the fold/expand on hover"). It points down
/// while the folders inside are drawn under the row (`Row::expanded`), right otherwise; a press on it folds or unfolds
/// the row and nothing else.
/// - ALWAYS: each folder on the way down to the open folder (folded or not: the open folder is inside it); the open
///   folder while it has folders inside (listed under it, or counted) or is folded; any other folder the person
///   unfolded.
/// - ONLY WHILE THE POINTER IS ON THE ROW: any other folder known to have folders inside (its count arrived).
/// - NONE: a folder not known to have folders inside, one that cannot be read or is only in the cloud, Falcon's own
///   folders, the reveal button.
///
/// `has_children`: the next row stands one level deeper.
pub(crate) fn arrow(row: &Row, has_children: bool) -> Arrow {
    if row.kind != Kind::Folder || !row.readable {
        return Arrow::None;
    }
    let inside = has_children || row.folders > 0;
    if row.on_path || row.expanded && !row.open || row.open && (row.folded || inside) {
        Arrow::Always
    } else if !row.open && !row.cloud && row.counted && row.folders > 0 {
        Arrow::Pointed
    } else {
        Arrow::None
    }
}

/// Where a row of `shape` at `level` stands (the boards' numbers, section C3: level `l` adds `l` x 18 px):
/// - the chevron at x 20, the name-only row's name at x 40, the thumbnail at x 40 and its name 60 px after it;
/// - Falcon's own folder's icon at x 22 and its name 20 px after it;
/// - the reveal button from its level's name (x 40), or from x 20 when it sits one step left of level 0 (`outside`).
/// - a row's arrow at its level's chevron place; the highlight and the wash start 6 px before it where it always
///   shows, and at the thumbnail or name (as on a row without one) where it shows only under the pointer.
pub(crate) fn place(level: usize, outside: bool, shape: Shape, arrow: Arrow, y: f32) -> Place {
    let l = level as f32 * INDENT;
    let chevron = 20.0 + l;
    let chevron_x = if arrow == Arrow::None { -1.0 } else { chevron };
    let pointed = arrow == Arrow::Pointed;
    let first = |x: f32| if arrow == Arrow::Always { chevron - 6.0 } else { x - 6.0 };
    match shape {
        Shape::Name => {
            let name_x = 40.0 + l;
            Place { y, h: NAME_PITCH, chevron_x, thumb_x: -1.0, name_x, wash_x: first(name_x), pointed }
        }
        Shape::Photos => {
            let thumb_x = 40.0 + l;
            Place { y, h: PHOTO_PITCH, chevron_x, thumb_x, name_x: thumb_x + 60.0, wash_x: first(thumb_x), pointed }
        }
        Shape::Own => {
            let icon_x = 22.0 + l;
            Place { y, h: NAME_PITCH, chevron_x: -1.0, thumb_x: icon_x, name_x: icon_x + 20.0, wash_x: icon_x - 6.0, pointed: false }
        }
        Shape::Button => {
            let x = if outside { 20.0 } else { 40.0 + l };
            Place { y, h: BUTTON_PITCH, chevron_x: -1.0, thumb_x: -1.0, name_x: x, wash_x: x, pointed: false }
        }
        Shape::Empty => Place { chevron_x: -1.0, thumb_x: -1.0, ..Place::default() },
    }
}

/// One row's shape and place with its top at `y` (`rows[i]`; its arrow looks at the row after it).
pub(crate) fn line(rows: &[Row], i: usize, y: f32) -> (Shape, Place) {
    let row = &rows[i];
    let s = shape(row);
    let next = rows.get(i + 1).filter(|n| n.kind != Kind::Button && n.level == row.level + 1);
    (s, place(row.level, row.outside, s, arrow(row, next.is_some()), y))
}

/// Every row's shape and place, in the model's order, and the tree's whole height. Arithmetic only: a tree of
/// thousands of rows is laid out without making a row.
pub(crate) fn layout(rows: &[Row]) -> (Vec<(Shape, Place)>, f32) {
    let mut y = TOP_PAD;
    let out = (0..rows.len())
        .map(|i| {
            let l = line(rows, i, y);
            y += l.1.h;
            l
        })
        .collect();
    (out, y + TOP_PAD)
}

/// How far beyond each end of the view a row is still in the window (two rows with photos), so a scroll step shows
/// rows that are already there.
pub(crate) const REACH: f32 = 2.0 * PHOTO_PITCH;

/// The rows of `lines` within [`REACH`] of the view (`scroll` px down the tree, `view_h` tall), as a range.
pub(crate) fn near_view(lines: &[(Shape, Place)], scroll: f32, view_h: f32) -> std::ops::Range<usize> {
    let first = lines.partition_point(|(_, p)| p.y + p.h <= scroll - REACH);
    let end = lines.partition_point(|(_, p)| p.y < scroll + view_h + REACH);
    first..end.max(first)
}

/// The count a row shows: the photos of the open folder, of the folders inside it and of any folder with photos once
/// counted (no thousands comma: the app never shows one); nothing for a folder in the cloud or one that cannot be
/// read, nothing before the count and nothing for no photos.
pub(crate) fn count_words(row: &Row, shape: Shape) -> String {
    let shows = matches!(shape, Shape::Photos | Shape::Own) && row.readable && !row.cloud && row.counted && row.photos > 0;
    if shows { row.photos.to_string() } else { String::new() }
}

/// Two clicks closer than this are one double click (the system's usual interval).
pub(crate) const DOUBLE_CLICK: Duration = Duration::from_millis(500);

thread_local! {
    /// The last click on a pin button of the pinned list.
    static LIST_UNPIN: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The open folder the kept thumbnails were last checked against while the panel was closed.
    static CLOSED_ON: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// What the closed panel keeps for its next opening on the same folder.
    static KEPT: RefCell<Option<Kept>> = const { RefCell::new(None) };
    /// How many slots of the tree were written to the window (a counting row: what a fold costs). Test builds only.
    #[cfg(test)]
    static WRITTEN: Cell<usize> = const { Cell::new(0) };
    /// How often every row's place was worked out again, and how many rows that was in all (a counting row: what an
    /// arriving fact costs). Test builds only.
    #[cfg(test)]
    static LAID_OUT: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// One slot of the tree written to the window: counted in test builds ([`written`]); the released app counts nothing.
fn wrote() {
    #[cfg(test)]
    WRITTEN.with(|w| w.set(w.get() + 1));
}

/// Every row's place worked out again, for `rows` rows: counted in test builds ([`laid_out`]); the released app counts
/// nothing.
fn laid(rows: usize) {
    #[cfg(test)]
    LAID_OUT.with(|l| l.set((l.get().0 + 1, l.get().1 + rows)));
    #[cfg(not(test))]
    let _ = rows;
}

/// How many slots of the tree were written to the window since the program started (a row's whole drawing each): the
/// work a fold, a scroll step or an arriving fact costs the window, for the rows that bound it.
#[cfg(test)]
pub(crate) fn written() -> usize {
    WRITTEN.with(Cell::get)
}

/// How often every row's place was worked out again since the program started ([`TreePanel::refresh`]), and how many
/// rows that was in all: the work that grows with the tree, for the rows that bound it.
#[cfg(test)]
pub(crate) fn laid_out() -> (usize, usize) {
    LAID_OUT.with(Cell::get)
}

/// A row gives the shown tree one answer about one folder, as a tick takes it from the service (`Feeder::give`); the
/// next tick takes it in.
#[cfg(test)]
pub(crate) fn give(fact: crate::folder_facts::Fact) {
    PANEL.with(|p| {
        if let Some(tree) = p.borrow_mut().as_mut().and_then(|p| p.tree.as_mut()) {
            tree.feeder.give(fact);
        }
    });
}

/// What the feeder's rows hold now, for a row that compares the window with them: each folder with a row, by its
/// path, with the count its row shows and whether it has a picture to draw.
#[cfg(test)]
pub(crate) fn held() -> HashMap<String, (String, bool)> {
    PANEL.with(|p| {
        let panel = p.borrow();
        let Some(tree) = panel.as_ref().and_then(|p| p.tree.as_ref()) else { return HashMap::new() };
        let rows = tree.feeder.model();
        rows.iter()
            .zip(&tree.lines)
            .filter(|(r, _)| r.kind != Kind::Button)
            .map(|(r, &(shape, at))| {
                let (sig, pixels) = row_facts(r, shape, at, false);
                (r.path.display().to_string(), (sig.count, pixels.is_some()))
            })
            .collect()
    })
}

/// WHAT A CLOSED PANEL KEEPS, so that opened again on the same folder it has its rows in its first picture: the open
/// folder, the names of its tree at rest ([`Seed`]), the service, the pinned folders as the last tick gave them (for
/// the rows' pin buttons: each tick while the panel is closed brings them up to date, so a pin or an unpin made
/// meanwhile is in the first picture) and the title row's folder as it was when a tick last found the open folder
/// unchanged (`live`, [`crate::title_row::live_folder`]). Kept when the panel closes with a tree whose names had
/// arrived. Dropped when another folder (or none) is open while the panel is closed, when Falcon itself has made,
/// removed or moved files or folders ([`forget_kept`]: its file operations, and Falcon's window coming back to the
/// front), and at the opening when the title row's folder is no longer `live` (the view changed after the last tick:
/// the photo view and a parked Library on another folder, say). Taken by the next tree made for that folder. Nothing
/// the person folded, unfolded or revealed is kept: the panel opens on its tree at rest, as it always did. Without
/// it, the panel opens as before this was kept: empty in its first picture, its rows from the tick.
struct Kept {
    open: PathBuf,
    seed: Seed,
    facts: FolderFacts,
    pins: Vec<PathBuf>,
    pin_keys: PinKeys,
    pins_seen: Option<u64>,
    live: Option<PathBuf>,
}

/// THE FOLDERS MAY HAVE CHANGED: what the closed panel keeps for its next opening is dropped, and that opening makes
/// its tree as before (its rows from the tick, the names read again). Called where Falcon already says that it changed
/// files (the photo view's reread, `file_queue.rs` `Reread::want`, after a delete, a recover, a move to `Rejected`, a
/// copy to `Picks`, an undo; the Library's `library_file_ops.rs` `changed`) and when Falcon's window comes back to
/// the front from another program (`main.rs`, the window's activation): a folder made or removed there is in the
/// tree's first names.
pub(crate) fn forget_kept() {
    KEPT.with(|k| k.borrow_mut().take());
}

/// The kept names for a tree made on `open`, taken (none: another folder, or nothing kept).
fn kept_seed(open: &Path) -> Option<Seed> {
    KEPT.with(|k| k.borrow_mut().take_if(|k| same_folder(&k.open, open)).map(|k| k.seed))
}

/// The top the feeder opens on: the open folder's grandparent (the owner's "1a"), or the highest folder there is.
pub(crate) fn top_for(open: &Path) -> PathBuf {
    let parent = open.parent().unwrap_or(open);
    parent.parent().unwrap_or(parent).to_owned()
}

/// The first picture's pixels, by their own buffer: the same pixels need no new image.
fn pixels_key(px: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> usize {
    px.as_bytes().as_ptr() as usize
}

/// Everything a row draws, in plain values: a row is written again only when this changed.
#[derive(Clone, Debug, PartialEq)]
struct Sig {
    shape: Shape,
    at: [u32; 6],
    pointed: bool,
    name: String,
    open: bool,
    readable: bool,
    can_open: bool,
    count: String,
    marks: Option<(usize, usize)>,
    picture: usize,
    cloud: bool,
    folded: bool,
    only_folders: bool,
    pinned: bool,
}

fn own_code(own: Own) -> i32 {
    match own {
        Own::Ordinary => 0,
        Own::Picks => 1,
        Own::Rejected => 2,
        Own::Export => 3,
    }
}

/// The folder has no photos of its own but holds folders (counted, readable, not only in the cloud): its row's empty
/// well shows the folders icon (`FolderLine.only-folders`).
pub(crate) fn only_folders(row: &Row) -> bool {
    row.kind == Kind::Folder && row.readable && !row.cloud && row.counted && row.photos == 0 && row.folders > 0
}

/// One row's drawing, its signature and the pixels key of its picture (0: none).
fn row_facts(row: &Row, shape: Shape, at: Place, pinned: bool) -> (Sig, Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>) {
    use falcon_decode::dir_class::can_open_cloud_folder;
    let pixels = match &row.cover {
        Some(Slot::Picture(p)) if shape == Shape::Photos => p.pixels().or_else(|| crate::folder_thumbs::get(&row.path)),
        _ => None,
    };
    let cloud = shape == Shape::Photos && (row.cloud || matches!(row.cover, Some(Slot::CloudOnly)));
    let marks = row.marks.as_ref().filter(|_| shape == Shape::Photos && row.counted && row.photos > 0 && !row.cloud);
    let sig = Sig {
        shape,
        at: [at.y, at.h, at.chevron_x, at.thumb_x, at.name_x, at.wash_x].map(f32::to_bits),
        pointed: at.pointed,
        name: row.name.clone(),
        open: row.open,
        readable: row.readable,
        can_open: row.readable || row.cloud && can_open_cloud_folder(crate::folder_opening::open_platform()),
        count: count_words(row, shape),
        marks: marks.map(|m| (m.positions.as_ptr() as usize, m.positions.len())),
        picture: pixels.as_ref().map_or(0, pixels_key),
        cloud,
        folded: !row.expanded,
        only_folders: only_folders(row),
        pinned,
    };
    (sig, pixels)
}

/// A row's picture for its pixels: the image made for the same pixels before (`images`, by folder), or a new one.
fn image_for(images: &HashMap<PathBuf, (usize, Image)>, path: &Path, px: slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> (usize, Image) {
    let key = pixels_key(&px);
    match images.get(path) {
        Some((had, image)) if *had == key => (key, image.clone()),
        _ => (key, Image::from_rgba8(px)),
    }
}

/// Check the cached pin keys, using the same identity as the search list and saved pin edits.
fn is_pinned(pins: &PinKeys, path: &Path, kind: Kind) -> bool {
    kind != Kind::Button && pins.contains(path)
}

fn tree_line(row: &Row, sig: &Sig, at: Place, picture: Image, slots: usize) -> ui::TreeLine {
    let marks = row.marks.as_ref().filter(|_| sig.marks.is_some());
    ui::TreeLine {
        line: ui::FolderLine {
            name: row.name.as_str().into(),
            path: row.path.display().to_string().into(),
            open: row.open,
            readable: row.readable,
            counted: row.counted,
            photos: i32::try_from(row.photos).unwrap_or(i32::MAX),
            folders: i32::try_from(row.folders).unwrap_or(i32::MAX),
            own: own_code(row.own),
            marks: ModelRc::new(VecModel::from(marks.map(|m| thin(&m.positions, slots)).unwrap_or_default())),
            picks: marks.map_or(0, |m| i32::try_from(m.picks).unwrap_or(i32::MAX)),
            rejects: marks.map_or(0, |m| i32::try_from(m.rejects).unwrap_or(i32::MAX)),
            thumb_valid: sig.picture != 0,
            thumb: picture,
            cloud: sig.cloud,
            only_folders: sig.only_folders,
            ..Default::default()
        },
        can_open: sig.can_open,
        shape: sig.shape as i32,
        y: at.y,
        h: at.h,
        chevron_x: at.chevron_x,
        thumb_x: at.thumb_x,
        name_x: at.name_x,
        wash_x: at.wash_x,
        marks_known: marks.is_some(),
        folded: sig.folded,
        arrow_pointed: at.pointed,
        pinned: sig.pinned,
        count: sig.count.as_str().into(),
        words: if sig.shape == Shape::Button {
            tr_format!("Show folders next to {name}", name = row.name).into()
        } else {
            Default::default()
        },
    }
}

/// The tree while the panel has an open folder.
struct TreePanel {
    feeder: Feeder,
    /// The installed photo list that has received this panel's latest reveal.
    shared_with: Option<u64>,
    /// The open folder as the title bar's row names it, and as it was last given to the feeder.
    open: PathBuf,
    spelled: PathBuf,
    /// The window's model: one SLOT for each row near the view (and slots that draw nothing).
    rows: Rc<VecModel<ui::TreeLine>>,
    /// What each slot holds: its row (the folder's path; none: the reveal button) and its drawing as written.
    slots: Vec<Option<(Option<PathBuf>, Sig)>>,
    slot_of: HashMap<Option<PathBuf>, usize>,
    /// Every row's shape and place, in the feeder's order (the window holds the ones near the view).
    lines: Vec<(Shape, Place)>,
    content_h: f32,
    /// The pictures made for the rows near the view, by folder, with the pixels they were made from.
    images: HashMap<PathBuf, (usize, Image)>,
    /// The scroll place and view height the rows near the view were last worked out for, and whether the rows changed
    /// since (their places, their facts, the pins).
    seen: (f32, f32),
    stale: bool,
    /// While the open folder's row is being kept in view: the scroll place set last (none before the first).
    aiming: bool,
    aimed_at: Option<f32>,
    /// How far the last layout moved the first row in view that is still there ([`TreePanel::refresh`]): the scroll
    /// place moves by as much, once ([`TreePanel::view`]).
    shift: f32,
    /// The rows (by their place in the feeder's order) a fact named since the rows near the view were last written:
    /// the ones [`TreePanel::redraw`] looks at. Emptied by a new layout, which looks at every row near the view.
    touched: Vec<usize>,
    dirty: bool,
    /// The folder whose row holds the two view buttons (the open folder's picture row), as last written.
    lib: Option<PathBuf>,
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

impl TreePanel {
    /// `seed`: the names the closed panel kept for this folder ([`Kept`]; none: a tree opened for the first time).
    fn new(app: &ui::MainWindow, facts: &FolderFacts, open: &Path, seed: Option<Seed>) -> Self {
        let rows = Rc::new(VecModel::default());
        app.set_folders_panel_rows(ModelRc::from(rows.clone()));
        app.set_folders_panel_scroll(0.0);
        TreePanel {
            feeder: match seed {
                Some(seed) => Feeder::open_seeded(facts, top_for(open), open.to_owned(), seed),
                None => Feeder::open(facts, top_for(open), open.to_owned()),
            },
            shared_with: None,
            open: open.to_owned(),
            spelled: open.to_owned(),
            rows,
            slots: Vec::new(),
            slot_of: HashMap::new(),
            lines: Vec::new(),
            content_h: 0.0,
            images: HashMap::new(),
            seen: (0.0, 0.0),
            stale: true,
            aiming: true,
            aimed_at: None,
            shift: 0.0,
            touched: Vec::new(),
            dirty: true,
            lib: None,
        }
    }

    /// Whether `open` is one of the tree's folders: a row the person can see or scroll to, or one a fold keeps out of
    /// the tree (a folder inside the folded open folder, opened from a front page or "Go to folder": the tree stays and
    /// its highlight moves, as unfolded).
    fn holds(&self, open: &Path) -> bool {
        self.feeder.model().iter().chain(self.feeder.parked()).any(|r| r.kind != Kind::Button && same_folder(&r.path, open))
    }

    fn share_with_photo_view(&mut self, app: &ui::MainWindow) {
        if app.get_library_view() || !crate::library_open::library_installed() { return; }
        let Some(session) = crate::library_open::session() else { return };
        let mut session = session.borrow_mut();
        let Some(id) = session.installed_session() else { return };
        if self.shared_with != Some(id) {
            session.reveal_shown(&self.feeder, app.get_roll_hide_helpers());
            self.shared_with = Some(id);
        }
    }

    /// The open folder in the service's own spelling: a folder listed beside it that is the same folder by name
    /// (`same_folder`) but spelled otherwise is the one on disk, so the feeder takes that one.
    fn respell(&mut self) {
        let other = self.feeder.model().iter().find(|r| {
            r.kind == Kind::Folder && !r.open && r.path != self.spelled && same_folder(&r.path, &self.spelled)
        });
        if let Some(r) = other {
            self.spelled = r.path.clone();
            self.feeder.set_open(self.spelled.clone());
        }
    }

    /// The feeder's news taken in ([`Feeder::take_changes`]). After a change of the rows themselves (or of the pins,
    /// or a press: `dirty`) every row's place is worked out again ([`TreePanel::refresh`]); after facts alone, only
    /// the rows they named are looked at ([`TreePanel::touch`]). `listing`: the search's list has the view.
    fn settle(&mut self, app: &ui::MainWindow, listing: bool) {
        // What the person pressed since the rows were last laid out (another folder opened; a fold; the button "Show
        // folders next to …"; a pin).
        let pressed = self.dirty;
        let changes = self.feeder.take_changes();
        self.dirty |= changes.layout;
        if !self.dirty {
            self.touch(&changes.facts);
        }
        if self.dirty {
            self.respell();
            // THE ROWS IN VIEW ARE HELD ONLY WHEN FOLDER NAMES ARRIVE LATE BY THEMSELVES (`TreePanel::refresh`). A
            // press keeps the picture it always had: a click on a folder closes the list up (the folders inside the
            // folder that was open leave it, and the rows under them move up), and the button's level, when it
            // arrives, pushes the list down. The hold never runs for a press, nor for the button's level
            // (`Changes::late`), nor while the search's list has the view.
            let hold = !listing && !pressed && changes.late();
            self.refresh(app, hold.then(|| -app.get_folders_panel_scroll()));
        }
    }

    /// A FACT COSTS ITS OWN ROW. A count, marks or a picture arrived for these folders and nothing else changed: each
    /// one's row is placed again where it stands (a count can give a row its arrow, which moves the row's own wash;
    /// no fact moves a row or changes its height, [`shape`]) and noted for [`TreePanel::redraw`]. No other row is
    /// looked at: with 1000 folders beside the open one, whose counts arrive three a tick while nothing in view
    /// waits, each tick costs three look-ups instead of every row's place. A folder a fold keeps out of the tree has
    /// no row here; a folder far from the view has a row and no slot, and is drawn from its facts when it comes near.
    fn touch(&mut self, facts: &[PathBuf]) {
        let rows = self.feeder.model();
        for path in facts {
            let Some(i) = self.feeder.index_of(path).filter(|i| *i < self.lines.len()) else { continue };
            let (shape, at) = self.lines[i];
            let now = line(rows, i, at.y);
            // Were a fact ever to change a row's shape or height, every row's place is worked out again.
            if now.0 != shape || now.1.h != at.h {
                self.dirty = true;
                return;
            }
            self.lines[i] = now;
            self.touched.push(i);
        }
    }

    /// Every row's place worked out again (after the feeder said the rows changed, or the pins did). No row is
    /// written here: [`TreePanel::view`] writes the ones near the view. `hold`: the tree's scroll place, when the
    /// rows in view are to be held where they are (none otherwise: [`TreePanel::settle`] says when).
    ///
    /// FOLDER NAMES THAT ARRIVE LATE ABOVE THE VIEW DO NOT MOVE IT. The folders of a slow unfold arrive after the
    /// person scrolled past that folder. The rows the person is looking at stay where they are: the first row in view
    /// that is still in the tree keeps its place on the screen, so the scroll place moves by as much as that row
    /// moved (`shift`). The rows in view are read from the window's own slots (each row near the view with its place
    /// as written), so this costs nothing for the rows outside it. The listing a press started is NOT cancelled when
    /// its row leaves the view: the person pressed the arrow, and scrolling away does not take that back (the folder
    /// is unfolded when they come back to it).
    fn refresh(&mut self, app: &ui::MainWindow, hold: Option<f32>) {
        self.dirty = false;
        // The rows in view before the new layout, from the top: their slot and their place.
        let view_h = app.get_folders_panel_view_h();
        let mut held: Vec<(usize, f32)> = Vec::new();
        if let Some(scroll) = hold {
            for (i, slot) in self.slots.iter().enumerate() {
                let Some((_, sig)) = slot else { continue };
                let (y, h) = (f32::from_bits(sig.at[0]), f32::from_bits(sig.at[1]));
                if y + h > scroll && y < scroll + view_h {
                    held.push((i, y));
                }
            }
            held.sort_by(|a, b| a.1.total_cmp(&b.1));
        }
        let rows = self.feeder.model();
        laid(rows.len());
        let (lines, content_h) = layout(rows);
        // The two view buttons go with their row: a tooltip one showed under a resting pointer goes too.
        let lib = rows.iter().zip(&lines).find(|(r, (shape, _))| r.open && *shape == Shape::Photos).map(|(r, _)| r.path.clone());
        if self.lib.is_some() && lib != self.lib {
            clear_library_tip(app);
        }
        self.lib = lib;
        self.lines = lines;
        if self.content_h != content_h {
            self.content_h = content_h;
            app.set_folders_panel_content_h(content_h);
        }
        self.stale = true;
        self.touched.clear();
        self.shift = held
            .iter()
            .find_map(|&(slot, y)| {
                let at = match &self.slots[slot].as_ref()?.0 {
                    Some(path) => self.feeder.index_of(path)?,
                    None => rows.iter().position(|r| r.kind == Kind::Button)?,
                };
                Some(self.lines[at].1.y - y)
            })
            .unwrap_or(0.0);
    }

    /// The open folder's row kept in view while the tree arrives; the rows near the view written into their slots; the
    /// rows in view told to the feeder. `listing`: the search's list shows in the panel's view, so the scroll place
    /// is the list's: the tree keeps the place it had, and its rows are kept current under the list.
    ///
    /// THE SCROLL PLACE AND THE ROWS ARE WORKED OUT FROM THE SAME HEIGHTS, IN THIS ONE STEP. `whole_h`: the height of
    /// everything the panel's scrolling view holds while the tree shows, the tree and the pinned list under it. The
    /// scroll place is decided here, once (the place the person left it at; moved with the rows in view when folder
    /// names arrived late above them; the open folder's row brought into view while the tree arrives; never past the
    /// list's end), written to the window, and the rows near THAT place are the ones written. So the first picture
    /// after a fold at the list's end has a row at every place in view, with a pinned list under the tree and without
    /// one. Nothing else moves the scroll place while the tree shows: the window's list does not correct it, and the
    /// pinned list under the tree only reads it.
    ///
    /// `back`: the tick in which the search's list leaves the view ([`Panel::show_tree`]): the place kept for the
    /// tree while the list had the view. It goes through the same step, so a tree that got shorter than that place
    /// allows meanwhile (the window made taller, a folder unpinned while the results showed) stands at its end in the
    /// first picture that shows it again, with its rows.
    fn view(&mut self, app: &ui::MainWindow, pins: &PinKeys, listing: bool, whole_h: f32, back: Option<f32>) {
        let reported = app.get_folders_panel_view_h();
        let (mut scroll, mut view_h) = (self.seen.0, reported);
        // Before the panel has reported its height (its first frame): the window's own, so that frame has its rows.
        if view_h <= 0.0 {
            view_h = app.window().size().height as f32 / app.window().scale_factor();
        }
        let shift = std::mem::take(&mut self.shift);
        if !listing {
            let shown_at = -app.get_folders_panel_scroll();
            let at = back.unwrap_or(shown_at);
            scroll = at;
            if self.aiming && self.aimed_at.is_some_and(|set| (set - scroll).abs() > 0.5) {
                self.aiming = false; // the person scrolled
            }
            // The rows in view stay where they are when rows came or went above them (`refresh`).
            scroll += shift;
            let open_row = if self.aiming { self.feeder.model().iter().position(|r| r.open).map(|i| self.lines[i].1) } else { None };
            if let Some(p) = open_row {
                if p.y < scroll || p.y + p.h > scroll + view_h {
                    scroll = (p.y - (view_h - p.h) / 2.0).min(self.content_h - view_h).max(0.0);
                }
            }
            // Never past the end of what the view holds (a fold made the list shorter, the last pinned folder left).
            if reported > 0.0 {
                scroll = scroll.min((whole_h - view_h).max(0.0)).max(0.0);
            }
            if scroll != shown_at {
                app.set_folders_panel_scroll(-scroll);
            }
            if self.aiming {
                if open_row.is_some() {
                    self.aimed_at = Some(scroll);
                }
                if !self.feeder.pending() {
                    self.aiming = false;
                }
            }
        }
        if !self.stale && self.seen == (scroll, view_h) {
            self.redraw(app, pins, scroll, view_h);
            return;
        }
        self.stale = false;
        self.touched.clear();
        self.seen = (scroll, view_h);
        let rows = self.feeder.model();
        let near = near_view(&self.lines, scroll, view_h);
        let key = |row: &Row| (row.kind != Kind::Button).then(|| row.path.clone());
        // The slots of the rows that left the reach are free again.
        let wanted: HashSet<Option<PathBuf>> = rows[near.clone()].iter().map(key).collect();
        let mut free: Vec<usize> = Vec::new();
        for (i, slot) in self.slots.iter_mut().enumerate() {
            match slot {
                Some((k, _)) if wanted.contains(k) => {}
                Some((k, _)) => {
                    self.slot_of.remove(k);
                    *slot = None;
                    free.push(i);
                }
                None => {}
            }
        }
        let mut emptied: HashSet<usize> = free.iter().copied().collect();
        // A slot that was empty before is taken after the ones just freed.
        free.extend((0..self.slots.len()).filter(|i| self.slots[*i].is_none() && !emptied.contains(i)));
        free.reverse();
        let slots = (MARKS_W * app.window().scale_factor()).ceil().max(1.0) as usize;
        let mut kept = HashMap::new();
        let mut on_screen = Vec::new();
        for (row, &(shape, at)) in rows[near.clone()].iter().zip(&self.lines[near]) {
            let k = key(row);
            if let Some(path) = k.as_ref().filter(|_| at.y + at.h > scroll && at.y < scroll + view_h) {
                on_screen.push(path.clone());
            }
            let (sig, pixels) = row_facts(row, shape, at, is_pinned(pins, &row.path, row.kind));
            let picture = match pixels {
                Some(px) => {
                    let (pk, image) = image_for(&self.images, &row.path, px);
                    kept.insert(row.path.clone(), (pk, image.clone()));
                    image
                }
                None => Image::default(),
            };
            let slot = match self.slot_of.get(&k) {
                Some(&i) => i,
                None => {
                    let i = free.pop().unwrap_or(self.slots.len());
                    self.slot_of.insert(k.clone(), i);
                    i
                }
            };
            emptied.remove(&slot);
            if slot == self.slots.len() {
                self.rows.push(tree_line(row, &sig, at, picture, slots));
                self.slots.push(Some((k, sig)));
                wrote();
            } else if self.slots[slot].as_ref().is_none_or(|(_, had)| *had != sig) {
                self.rows.set_row_data(slot, tree_line(row, &sig, at, picture, slots));
                self.slots[slot] = Some((k, sig));
                wrote();
            }
        }
        // A slot whose row left and that no row took draws nothing.
        for slot in emptied {
            self.rows.set_row_data(slot, ui::TreeLine { shape: Shape::Empty as i32, chevron_x: -1.0, thumb_x: -1.0, ..Default::default() });
            wrote();
        }
        self.images = kept;
        if !listing {
            self.feeder.set_on_screen(&on_screen);
        } else {
            // The search's list covers the tree: none of the tree's rows is in view.
            self.feeder.hidden();
        }
    }

    /// The rows a fact named since the rows near the view were last written ([`TreePanel::touch`]), written again
    /// where their drawing changed: the rows in view first, then the ones within reach of it. Nothing moved and the
    /// view is where it was, so no other row is looked at and no slot changes hands. A row without a slot (outside the
    /// reach) is left: [`TreePanel::view`] draws it from its facts when it comes near.
    fn redraw(&mut self, app: &ui::MainWindow, pins: &PinKeys, scroll: f32, view_h: f32) {
        if self.touched.is_empty() {
            return;
        }
        let mut touched = std::mem::take(&mut self.touched);
        touched.sort_unstable();
        touched.dedup();
        touched.sort_by_key(|&i| {
            let p = self.lines[i].1;
            !(p.y + p.h > scroll && p.y < scroll + view_h)
        });
        let slots = (MARKS_W * app.window().scale_factor()).ceil().max(1.0) as usize;
        let rows = self.feeder.model();
        for i in touched {
            let row = &rows[i];
            let key = (row.kind != Kind::Button).then(|| row.path.clone());
            let Some(&slot) = self.slot_of.get(&key) else { continue };
            let (shape, at) = self.lines[i];
            let (sig, pixels) = row_facts(row, shape, at, is_pinned(pins, &row.path, row.kind));
            if self.slots[slot].as_ref().is_some_and(|(_, had)| *had == sig) {
                continue;
            }
            let picture = match pixels {
                Some(px) => {
                    let (pk, image) = image_for(&self.images, &row.path, px);
                    self.images.insert(row.path.clone(), (pk, image.clone()));
                    image
                }
                None => {
                    self.images.remove(&row.path);
                    Image::default()
                }
            };
            self.rows.set_row_data(slot, tree_line(row, &sig, at, picture, slots));
            self.slots[slot] = Some((key, sig));
            wrote();
        }
    }
}

/// A panel opening owns its optional tree and the search independently.
#[derive(Default)]
struct Panel {
    tree: Option<TreePanel>,
    search: crate::folder_search::Search,
    facts: Option<FolderFacts>,
    /// The pinned folders as last given to the tick, with their list's revision (the rows' pin buttons), and the same
    /// folders by pin identity, for a row's look-up ([`is_pinned`]).
    pins: Vec<PathBuf>,
    pin_keys: PinKeys,
    pins_seen: Option<u64>,
}

impl Panel {
    /// The tree follows the open folder and takes in the feeder's answers; every row's place is worked out again when
    /// something changed. No row is written here ([`Panel::show_tree`], after the search's own tick).
    /// `listing`: the search's list shows in the panel's view (the scroll place is the list's, not the tree's).
    fn sync_tree(&mut self, app: &ui::MainWindow, facts: &FolderFacts, open: Option<&Path>, listing: bool) {
        let Some(open) = open else {
            if self.tree.take().is_some() {
                clear_library_tip(app);
                app.set_folders_panel_rows(ModelRc::default());
                app.set_folders_panel_content_h(0.0);
            }
            return;
        };
        if self.tree.as_ref().is_some_and(|t| !same_folder(&t.open, open) && !t.holds(open))
            && self.tree.take().is_some_and(|t| t.lib.is_some()) {
            clear_library_tip(app);
        }
        let tree = self.tree.get_or_insert_with(|| TreePanel::new(app, facts, open, kept_seed(open)));
        if !same_folder(&tree.open, open) {
            tree.open = open.to_owned();
            tree.spelled = open.to_owned();
            tree.feeder.set_open(open.to_owned());
            tree.dirty = true;
            tree.aiming = true;
            tree.aimed_at = None;
        }
        tree.feeder.tick();
        tree.settle(app, listing);
        tree.share_with_photo_view(app);
        // The open row's photo view button is the active one only while the photo view shows the row's own list: not
        // while it shows a list the Library opened on another folder (the rule of the pair's press,
        // `folder_opening.rs`).
        let elsewhere = crate::library_open::library_installed()
            && crate::roll_open::library_at().is_some_and(|at| !same_folder(&at, open));
        if app.get_folders_panel_elsewhere() != elsewhere {
            app.set_folders_panel_elsewhere(elsewhere);
        }
    }

    /// The tree's scroll place decided and its rows near the view written ([`TreePanel::view`]), after the tree's and
    /// the search's ticks, so the heights it works from are this tick's: the tree's own and, while the tree shows, the
    /// pinned list's under it (the search's pinned folders, as `find` lays them out right after).
    /// `listing`: as for [`Panel::sync_tree`]; the tree does not own the scroll place either in the tick in which the
    /// search's list takes the view.
    ///
    /// THE TICK THAT COMES BACK FROM THE SEARCH'S LIST (`listing`, and the search shows the tree again): the tree
    /// takes the view back here, at the place kept for it (`find::kept_tree_place`; from its top while it is bringing
    /// its open folder's row into view), through the same step as every other tick. `find` then only shows the tree.
    fn show_tree(&mut self, app: &ui::MainWindow, listing: bool) {
        let Some(tree) = &mut self.tree else { return };
        let tree_shows = matches!(self.search.view(), crate::folder_search::View::Tree);
        let whole_h = find::tree_and_tail_height(tree.content_h, if tree_shows { self.search.total() } else { 0 });
        let back = find::kept_tree_place().filter(|_| listing && tree_shows).map(|kept| if tree.aiming { 0.0 } else { kept });
        tree.view(app, &self.pin_keys, (listing && back.is_none()) || !tree_shows, whole_h, back);
    }
}

/// Follow the active title row or the accepted scan location while the panel is open.
pub(crate) fn frame_at_location(
    app: &ui::MainWindow, facts: &FolderFacts, active: Option<&Path>,
    memory: Option<&crate::folder_opening::FolderMemory>, pins: Option<&crate::pinned_folders::screen::State>,
    returned: bool,
) {
    PANEL.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else { return };
        // During a scan and on a landing without photos the title crumb can be absent.
        // The accepted scan path survives both and is empty on a bare launch.
        let scanned = memory.filter(|_| active.is_none()).map(|m| m.scanned_dir.borrow());
        let open = active.or_else(|| scanned.as_ref().filter(|p| !p.is_empty()).map(|p| Path::new(p.as_str())));
        // The kept thumbnails (`folder_thumbs.rs`) outlive the panel; with no folder open (the start screen) only the
        // pinned folders' stay, the panel shown or not.
        if let Some(pins) = pins {
            crate::folder_thumbs::set_pins(pins.paths());
        }
        if open.is_none() {
            crate::folder_thumbs::leave();
        }
        if !app.get_folders_panel_open() {
            // The panel closes: its tree's names are kept for its next opening on this folder ([`Kept`]). Another
            // folder open while it is closed, or none, drops them.
            if let Some((panel, tree, facts)) = slot.as_ref().and_then(|p| Some((p, p.tree.as_ref()?, p.facts.as_ref()?))) {
                let kept = tree.feeder.seed().map(|seed| Kept {
                    open: tree.open.clone(),
                    seed,
                    facts: facts.clone(),
                    pins: panel.pins.clone(),
                    pin_keys: panel.pin_keys.clone(),
                    pins_seen: panel.pins_seen,
                    live: None,
                });
                KEPT.with(|k| *k.borrow_mut() = kept);
            }
            KEPT.with(|k| {
                let mut k = k.borrow_mut();
                k.take_if(|k| open.is_none_or(|open| !same_folder(&k.open, open)));
                if let Some(kept) = k.as_mut() {
                    // The open folder is the kept one at this tick: the title row's folder now is the one to find at
                    // the opening.
                    kept.live = crate::title_row::live_folder(app);
                    // The pinned folders as this tick gives them.
                    if let Some(pins) = pins.filter(|p| kept.pins_seen != Some(p.paths_revision())) {
                        kept.pins_seen = Some(pins.paths_revision());
                        kept.pins = pins.paths().to_vec();
                        kept.pin_keys = PinKeys::new(&kept.pins, Default::default());
                    }
                }
            });
            // A completely different folder list opened while the panel is closed releases them too (the tree a
            // shown panel would stand on; asked once for each open folder).
            if let Some(open) = open {
                CLOSED_ON.with(|last| {
                    let mut last = last.borrow_mut();
                    if last.as_deref() != Some(open) {
                        crate::folder_thumbs::enter(&top_for(open));
                        *last = Some(open.to_owned());
                    }
                });
            }
            if slot.take().is_some() {
                app.set_folders_panel_rows(ModelRc::default());
                app.set_folders_panel_content_h(0.0);
            }
            return;
        }
        let panel = slot.get_or_insert_with(Panel::default);
        panel.facts.get_or_insert_with(|| facts.clone());
        if let Some(pins) = pins.filter(|p| panel.pins_seen != Some(p.paths_revision())) {
            // A folder left the pinned list: its row's button may have gone from under a resting pointer.
            if pins.paths().len() < panel.pins.len() {
                clear_tip(app, &tr_format!("Unpin"));
            }
            panel.pins_seen = Some(pins.paths_revision());
            panel.pins = pins.paths().to_vec();
            panel.pin_keys = PinKeys::new(&panel.pins, Default::default());
            if let Some(tree) = &mut panel.tree {
                tree.dirty = true;
            }
        }
        let listing = find::listing();
        panel.sync_tree(app, facts, open, listing);
        if returned { panel.search.window_returned(); }
        let reach = panel.tree.as_ref().filter(|t| panel.search.started() && t.feeder.reach_known()).map(|t| t.feeder.reach());
        panel.search.tick(facts, open, reach, pins);
        panel.show_tree(app, listing);
    });
    // The search's list, after the tick and outside the panel's borrow (it reads the search through its own calls).
    find::frame(app);
}

/// The tree's whole height (none without a tree): the pinned list stands under it.
fn tree_height() -> Option<f32> {
    PANEL.with(|p| p.try_borrow().ok().and_then(|p| p.as_ref().and_then(|p| p.tree.as_ref()).map(|t| t.content_h)))
}

/// Whether the tree is bringing its open folder's row into view (a new tree, or another open folder): for the rows.
#[cfg(test)]
fn tree_aiming() -> bool {
    PANEL.with(|p| p.try_borrow().ok().is_some_and(|p| p.as_ref().and_then(|p| p.tree.as_ref()).is_none_or(|t| t.aiming)))
}

#[cfg(test)]
fn frame_tick(
    app: &ui::MainWindow, facts: &FolderFacts, open: Option<&Path>,
    pins: Option<&crate::pinned_folders::screen::State>, returned: bool,
) {
    frame_at_location(app, facts, open, None, pins, returned);
}

#[cfg(test)]
pub(crate) fn tick(app: &ui::MainWindow, facts: &FolderFacts, open: Option<&Path>) {
    frame_tick(app, facts, open, None, false);
}

/// The open row's view buttons' tooltip taken down (its text and its place), when one of them is the one showing.
fn clear_library_tip(app: &ui::MainWindow) {
    clear_tip(app, &tr_format!("Show all in library"));
    clear_tip(app, &tr_format!("Show all in photo view"));
    clear_tip(app, &tr_format!("Already in library view"));
    clear_tip(app, &tr_format!("Already in photo view"));
}

/// A positioned tooltip of the panel taken down (its text and its place), when it is the one showing.
fn clear_tip(app: &ui::MainWindow, words: &str) {
    let tip = app.global::<ui::Tip>();
    if tip.get_text().as_str() == words {
        tip.set_text("".into());
        tip.set_cy(0.0);
    }
}

/// Whether the tree or search has work or answers for the frame tick.
pub(crate) fn pending() -> bool {
    PANEL.with(|p| p.try_borrow().ok().is_some_and(|p| p.as_ref().is_some_and(|panel| {
        panel.search.pending() || panel.tree.as_ref().is_some_and(|t| t.dirty || t.feeder.pending())
    })))
}

/// The tree button and the search button share this reveal, including sharing with the photo view.
pub(crate) fn reveal(app: &ui::MainWindow) {
    PANEL.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else { return };
        let Some(panel) = slot.as_mut() else { return };
        let Some(tree) = &mut panel.tree else { return };
        if tree.feeder.reveal_next() {
            tree.shared_with = None;
            tree.share_with_photo_view(app);
        }
        tree.dirty = true;
    });
}

/// A folder's arrow pressed (`path`: its row's folder): the row folds, or unfolds (the owner, 30 November 2026: "it
/// should be able to collapse the opened one so that the user can see the rest of the folders at the same level"; 1
/// December 2026: "every folder should show the fold/expand on hover [...] clicking on it only does
/// folding/unfolding, and does not change the current viewing folder"). Only the tree changes; the open folder, the
/// photos and the arrows' reach stay as they are.
///
/// THE PRESS IS ANSWERED HERE, IN ITS OWN PICTURE: the rows' places are worked out and the rows near the view written
/// before this returns (the tick's own two steps, [`TreePanel::settle`] and [`Panel::show_tree`], and the pinned list
/// under the tree, [`find::frame`]), so the window never paints the old rows after the press. The folders of a folder
/// unfolded for the first time are listed in the background and arrive with a later tick.
pub(crate) fn fold(app: &ui::MainWindow, path: &str) {
    let folded = PANEL.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else { return false };
        let Some(panel) = slot.as_mut() else { return false };
        let Some(tree) = panel.tree.as_mut() else { return false };
        tree.feeder.toggle_fold(Path::new(path));
        // The person's own act: the list is theirs from here. Without this, in the first seconds of a tree (its
        // facts still arriving) the rows an unfold adds above the open row would make the list jump back to it.
        tree.aiming = false;
        tree.dirty = true;
        let listing = find::listing();
        tree.settle(app, listing);
        panel.show_tree(app, listing);
        true
    });
    // Outside the panel's borrow, as after a tick (the list reads the search through its own calls).
    if folded {
        find::frame(app);
    }
}

/// THE PANEL OPENS (the window's one opener of the panel, `open-folders-panel`, calls this in the press's own
/// handler). Opened again on the folder it was closed on, the panel has its rows in the first picture of its slide:
/// the tree is made here from the names the closed panel kept ([`Kept`]), its rows placed and the ones near the view
/// written, the open folder's row brought into view as for any new tree. The names are asked again as for a tree
/// opened the first time (the tick's answers replace the kept ones), and the rows' counts and marks arrive as they
/// always did; their thumbnails are the panel's kept ones. Nothing kept (or dropped: [`Kept`]), or another folder open
/// since: the tick makes the tree as before. The pinned list under the tree comes with the first tick (it is the search's, which
/// reads the pinned folders there). "Go to folder" does not call this (its field takes the keyboard and the pinned
/// folders take the list): the tick makes its tree under that list, from the kept names too.
pub(crate) fn opened(app: &ui::MainWindow) {
    let made = PANEL.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else { return false };
        if slot.as_ref().is_some_and(|p| p.tree.is_some()) {
            return false;
        }
        let Some(kept) = KEPT.with(|k| k.borrow_mut().take()) else { return false };
        // The view changed since the last tick (its folder is another): the tick makes the tree, as before.
        if crate::title_row::live_folder(app) != kept.live {
            return false;
        }
        let panel = slot.get_or_insert_with(Panel::default);
        let mut tree = TreePanel::new(app, &kept.facts, &kept.open, Some(kept.seed));
        panel.facts.get_or_insert(kept.facts);
        // The pinned folders as the last tick gave them, for the rows' pin buttons; the tick reads them again.
        panel.pins = kept.pins;
        panel.pin_keys = kept.pin_keys;
        // The search has not had a tick with this folder: told here, it says that the tree shows.
        panel.search.open_on(&kept.open);
        let listing = find::listing();
        tree.settle(app, listing);
        panel.tree = Some(tree);
        panel.show_tree(app, listing);
        true
    });
    if made {
        find::frame(app);
    }
}

/// Wire the tree's reveal button and the rows' arrows (the fold), and the search field's effects to the search's calls ([`search`]): typing, Up and
/// Down, a choice (a click on a row, or Enter), the cancel and the list's own reveal button. A choice answers with the
/// folder to open, which the window sends through the tree rows' own door (`title-crumb(0, path)`).
pub(crate) fn wire(app: &ui::MainWindow) {
    let weak = app.as_weak();
    app.on_folders_panel_reveal(move || {
        if let Some(app) = weak.upgrade() { reveal(&app); }
    });
    let weak = app.as_weak();
    app.on_folders_panel_fold(move |path| {
        if let Some(app) = weak.upgrade() { fold(&app, path.as_str()); }
    });
    let weak = app.as_weak();
    app.on_folders_panel_opening(move || {
        if let Some(app) = weak.upgrade() { opened(&app); }
    });
    // The pinned list closes up when a folder is unpinned: the next folder stands under the pointer a frame or two
    // later, button and all. The second click of a double click is therefore not an unpin.
    let weak = app.as_weak();
    app.on_folders_list_unpin(move |path| {
        let now = Instant::now();
        let again = LIST_UNPIN.with(|last| last.replace(Some(now))).is_some_and(|last| now.duration_since(last) < DOUBLE_CLICK);
        if again { return; }
        if let Some(app) = weak.upgrade() { app.invoke_unpin_folder(path); }
    });
    app.set_folders_find_key(crate::platform::PLATFORM.go_to_folder_shortcut_display.into());
    app.set_folders_panel_chord(crate::platform::PLATFORM.folders_panel_shortcut_display.into());
    app.on_folders_find_focus(|on| if on { search::activate() } else { search::rest() });
    app.on_folders_find_edited(|text| search::edit(text.into()));
    app.on_folders_find_step(|by| {
        search::step(by as isize);
        find::stepped();
    });
    app.on_folders_find_choose(|index| {
        search::choose(usize::try_from(index).ok()).map(|p| p.display().to_string()).unwrap_or_default().into()
    });
    app.on_folders_find_cancel(search::cancel);
    let weak = app.as_weak();
    app.on_folders_find_reveal(move || {
        if let Some(app) = weak.upgrade() { search::reveal(&app); }
    });
}

/// Rust entry points for the panel field, including a focus request before its first frame.
pub(crate) mod search {
    use super::{Panel, PANEL};
    use crate::folder_search::{ResultRow, View};
    use std::{ops::Range, path::PathBuf};

    pub(crate) struct Status {
        pub(crate) view: View,
        pub(crate) active: bool,
        pub(crate) text: String,
        pub(crate) total: usize,
        pub(crate) highlighted: Option<usize>,
        pub(crate) button_folder: Option<String>,
        pub(crate) can_widen: bool,
    }

    // A callback can run while a frame updates the panel. Refuse that call like the tree does.
    fn with_panel_mut<R: Default>(action: impl FnOnce(&mut Option<Panel>) -> R) -> R {
        PANEL.with(|cell| {
            let Ok(mut slot) = cell.try_borrow_mut() else { return R::default() };
            action(&mut slot)
        })
    }

    /// Focus the field. The next frame refreshes pins, and refreshes names after a window return.
    pub(crate) fn activate() {
        with_panel_mut(|p| p.get_or_insert_with(Default::default).search.activate());
    }

    /// Hand focus back to the caller while preserving any typed text and its matches.
    pub(crate) fn rest() {
        with_panel_mut(|p| {
            if let Some(p) = p { p.search.rest(); }
        });
    }

    /// Keep visible rows until the first reply for the new text, then highlight its first row.
    pub(crate) fn edit(text: String) {
        with_panel_mut(|p| p.get_or_insert_with(Default::default).search.edit(text));
    }

    /// Move the keyboard highlight by a signed number of rows, stopping at either end.
    pub(crate) fn step(delta: isize) {
        with_panel_mut(|p| {
            if let Some(p) = p { p.search.step(delta); }
        });
    }

    /// Pick a visible row by index, or pass None for Enter (ignored until the current text has rows).
    /// Open the returned readable folder through title-crumb(0, path).
    pub(crate) fn choose(index: Option<usize>) -> Option<PathBuf> {
        with_panel_mut(|p| p.as_mut()?.search.choose(index))
    }

    /// Clear the text, return the field to rest and restore the tree or the start screen's pins.
    pub(crate) fn cancel() {
        with_panel_mut(|p| {
            if let Some(p) = p { p.search.cancel(); }
        });
    }

    /// Widen the search through the panel's real tree reveal. The frame tick observes its new reach.
    pub(crate) fn reveal(app: &crate::ui::MainWindow) {
        if status().is_some_and(|s| s.can_widen) { super::reveal(app); }
    }

    /// Current mode, typed text, highlighted index, total and reveal-button data. None when closed or busy.
    pub(crate) fn status() -> Option<Status> {
        PANEL.with(|cell| {
            let p = cell.try_borrow().ok()?;
            let panel = p.as_ref()?;
            let feeder = panel.tree.as_ref().map(|tree| &tree.feeder);
            let button = feeder.and_then(|f| f.reveal_folder());
            Some(Status {
                view: panel.search.view(), active: panel.search.active, text: panel.search.text.clone(),
                total: panel.search.total(), highlighted: panel.search.highlighted(),
                button_folder: button.map(|p| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned()),
                can_widen: feeder.is_some_and(|f| f.can_widen()),
            })
        })
    }

    /// Report the half-open viewport range and read those rows. An empty range releases visible pictures.
    pub(crate) fn rows(range: Range<usize>) -> Vec<ResultRow> {
        with_panel_mut(|p| {
            let Some(panel) = p else { return Vec::new() };
            let Some(facts) = &panel.facts else { return Vec::new() };
            panel.search.rows(facts, range)
        })
    }
}
/// Whether a feeder is open, and for which open folder (for the tests).
#[cfg(test)]
pub(crate) fn feeding() -> Option<PathBuf> {
    PANEL.with(|p| p.borrow().as_ref().and_then(|p| p.tree.as_ref()).map(|t| t.spelled.clone()))
}

#[cfg(test)]
#[path = "folders_panel_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "folders_panel_kept_tests.rs"]
mod kept_tests;
#[cfg(test)]
#[path = "folders_panel_pin_tests.rs"]
mod pin_tests;
#[cfg(test)]
#[path = "folders_panel_views_tests.rs"]
mod views_tests;
#[cfg(test)]
#[path = "folders_panel_here_tests.rs"]
mod here_tests;
#[cfg(test)]
#[path = "folders_panel_outside_tests.rs"]
mod outside_tests;

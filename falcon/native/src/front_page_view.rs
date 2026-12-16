//! THE FRONT PAGE OF FOLDER CARDS, ON THE SCREEN (stage 6, 29 November 2026; `BRIEF-FRONTPAGE-the-front-page-of-folder-cards.md`).
//! The page (front_page.slint, `FrontPage`) stands on the photo side while a folder whose photos are all in folders
//! inside it is open (the window's `front-page-folder`). This file keeps the page's one [`Feeder`] (front_page.rs, which
//! asks the folder facts service), works out where every card and every part of a card stands ([`layout`],
//! [`card_parts`], [`block_parts`]: pure functions, so the tests check the numbers), and writes into the window only
//! the cards near the view. It lists no folder, counts no photo, reads no review file and decodes no picture itself.
//! A pinned folder on the start screen is the same card at two thirds: its row is made by the same [`card_row`], and
//! the start screen's rows are laid out here beside the page's ([`pinned_layout`], [`plus_dashes`]);
//! `pinned_folders/screen.rs` writes them.
//!
//! - THE FEEDER: opened when a front page's folder is accepted (the window's `front-page-folder` names it), dropped when
//!   that changes or empties (another folder, a folder with photos of its own, no folder). While the Library is shown
//!   over the page the feeder stays and nothing is on screen, so its covers' pixels are let go and it works ahead.
//! - KEPT FOR BACK: a page left for another place while it is a place of the title bar's Back and Forward chain
//!   (`front_nav`: every front page shown is, until the chain drops it) is parked with its feeder, its counted cards and
//!   their layout (nothing on screen, so its pictures are let go), and put back when Back or Forward opens its folder
//!   again (only they: any other open of that folder builds the page fresh): the cards stand at once, counted and at
//!   their heights, and the feeder asks again (`Feeder::reopen`), so what changed while the person was away (marks,
//!   photos, folders) replaces what the cards show, in place. The parked pages are those the chain still holds; they
//!   go when it drops them (a new step from the middle of the chain drops what was ahead).
//! - ON WINDOW ACTIVATION: an already shown front page asks again the same way, keeping its scroll place. The
//!   activation is consumed if the page is hidden or its feeder is still working.
//! - THE TICK ([`tick`], from the frame tick after the title bar's row): drains the feeder, and writes the cards that
//!   changed. It stays at its full rate while the feeder has work ([`pending`], in the tick's list of live work).
//! - EACH FRAME ([`before_render`], in Slint's `BeforeRendering`, before the frame is drawn): when the window's width,
//!   the page's height, its scroll place or the display scale (the marks bar's room, [`marks_room`]) changed, the page
//!   is laid out again and the cards in view are told to the
//!   feeder (`Feeder::set_on_screen`, in the order the person reads them).
//! - WHAT THE WINDOW HOLDS: only the cards within one view's height above the view and two below it (`front-cards`),
//!   each with its place, a run of the page's cards moved BY ITS ENDS (`window_rows.rs`; LAG7, the owner's report 11:
//!   wheel-scrolling a page made every held card again, about 56 on the owner's 4K screen, each time a row of cards
//!   passed one view above the top edge). When the view
//!   moves, the cards that left the run are removed and the cards that entered are added; a card that stays keeps its
//!   elements and its pictures and is not looked at again unless its facts, its place, whether it is in view or the
//!   display scale changed;
//!   then it is written in place only when something it draws changed ([`Sig`]). The run is made whole only after a
//!   jump that keeps no card. A picture becomes an image once, when it arrives (an image is kept by the picture's own
//!   pixels, [`ImageKey`]: the same pixels are the same buffer, which the graphics card keeps), and the images of cards
//!   that leave the run are let go.
//! - AFTER BACK: the page's scroll place when the person left it (`front_nav`'s `take_restored_scroll`) is set
//!   once the page's cards are laid out, and set again as cards above it are counted and their rows grow, until the
//!   person scrolls or every card is counted.
//! - THE END OF THE PAGE: a scroll place past the page's end (the window made wider or taller, a side panel closed) is
//!   brought back to the end at the next layout.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[cfg(test)]
use slint::Model;
use slint::{ComponentHandle, Image, ModelRc, VecModel};

use crate::folder_facts::{FolderFacts, Own};
use crate::folder_opening::front_nav;
use crate::front_page::{Block, Card, Feeder, Kind, Page, Slot};
use crate::ui;

/// A card's width (the boards' 480; the owner, 29 November 2026, "3a": the cards keep their width).
pub(crate) const CARD_W: f32 = 480.0;
/// The gap between the grid's columns and between its rows (the boards' numbers).
pub(crate) const COL_GAP: f32 = 12.0;
pub(crate) const ROW_GAP: f32 = 36.0;
/// The least room left and right of the grid (the boards' side margin).
pub(crate) const SIDE: f32 = 68.0;
/// The first row's top on the page (under the heading, the detail line and the page button) and the room under the
/// last row.
pub(crate) const TOP: f32 = 100.0;
pub(crate) const BOTTOM: f32 = 64.0;
/// A card's cover height, the marks bar's top and the height of the built pair "Show all in photo view" | "Show all in
/// library" (`PillBtn`,
/// `Theme.hit-compact`).
pub(crate) const COVER_H: f32 = 212.0;
pub(crate) const BAR_Y: f32 = 246.0;
#[cfg(test)]
pub(crate) const BUTTON_H: f32 = 24.0;
/// A block's name line: its height at the block's foot.
const NAME_H: f32 = 17.0;

/// A rectangle in its parent, in px of the interface.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct Rect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

impl Rect {
    pub(crate) const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub(crate) fn ui(self) -> ui::FrontRect {
        ui::FrontRect { x: self.x, y: self.y, w: self.w, h: self.h }
    }
    /// The rectangle at `s` times its size and place (a card's cover drawn at two thirds).
    fn scaled(self, s: f32) -> Self {
        Self { x: self.x * s, y: self.y * s, w: self.w * s, h: self.h * s }
    }
}

/// What a card shows (`FrontCard.look`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// Not counted yet, not readable, or only in the cloud: its name only.
    Name = 0,
    /// Its own photos only: three covers and the marks bar.
    Photos = 1,
    /// Only folders: its blocks and the pair "Show all in photo view" | "Show all in library".
    Folders = 2,
    /// Photos and folders: the photos at the left, a column of blocks at the right, the bar, then the button.
    Both = 3,
    /// Nothing to show: "No photos".
    Empty = 4,
    /// A pinned folder that is away (its drive is not connected, or the folder is gone): the dark empty cover and
    /// "not connected" (the start screen only, [`pinned_look`]).
    Away = 5,
}

pub(crate) fn look(card: &Card) -> Look {
    if !card.counted || !card.readable || card.cloud {
        Look::Name
    } else {
        match (card.photos > 0, !card.blocks.is_empty()) {
            (true, false) => Look::Photos,
            (false, true) => Look::Folders,
            (true, true) => Look::Both,
            (false, false) => Look::Empty,
        }
    }
}

/// A card's height by its look (the boards' numbers: the card has no built counterpart): the cover and the name line,
/// 240; with the marks bar, 254; with the button's footer, 290 (only folders) and 304 (photos and folders, the owner's
/// "1b"). The footer is the boards' 40 px; the built button in it is 24 px tall (`BUTTON_H`), at its top.
pub(crate) fn card_height(look: Look) -> f32 {
    match look {
        Look::Name | Look::Empty | Look::Away => 240.0,
        Look::Photos => BAR_Y + 8.0,
        Look::Folders => 250.0 + 40.0,
        Look::Both => 264.0 + 40.0,
    }
}

/// The tops of a card's marks bar and of its button (-1: none).
pub(crate) fn bar_and_button(look: Look) -> (f32, f32) {
    match look {
        Look::Photos => (BAR_Y, -1.0),
        Look::Folders => (-1.0, 250.0),
        Look::Both => (BAR_Y, 264.0),
        Look::Name | Look::Empty | Look::Away => (-1.0, -1.0),
    }
}

/// How many columns fit in a page `width` wide: as many 480 px cards, 12 px apart, as leave at least the side margin
/// at each side; one at the least.
pub(crate) fn columns(width: f32) -> usize {
    (((width - 2.0 * SIDE + COL_GAP) / (CARD_W + COL_GAP)).floor() as usize).max(1)
}

/// The page laid out: every card's place, the page's height and the grid's left edge and width (the heading and the
/// page button stand on them).
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Layout {
    pub(crate) cards: Vec<Rect>,
    pub(crate) content_h: f32,
    pub(crate) grid_x: f32,
    pub(crate) grid_w: f32,
}

/// The grid: rows of as many columns as fit ([`columns`]), the grid as wide as its widest row and centred, a short
/// last row centred under it, each row as tall as its tallest card, the rows 36 px apart. Whole px, so the cards'
/// edges fall on pixels.
pub(crate) fn layout(width: f32, looks: &[Look]) -> Layout {
    let cols = columns(width);
    let span = |k: usize| k as f32 * CARD_W + k.saturating_sub(1) as f32 * COL_GAP;
    let grid_w = span(cols.min(looks.len().max(1)));
    let grid_x = ((width - grid_w) / 2.0).floor();
    let mut cards = Vec::with_capacity(looks.len());
    let mut y = TOP;
    for row in looks.chunks(cols) {
        let x0 = ((width - span(row.len())) / 2.0).floor();
        let h = row.iter().map(|&l| card_height(l)).fold(0.0, f32::max);
        for (i, &l) in row.iter().enumerate() {
            cards.push(Rect::new(x0 + i as f32 * (CARD_W + COL_GAP), y, CARD_W, card_height(l)));
        }
        y += h + ROW_GAP;
    }
    let content_h = if looks.is_empty() { TOP + BOTTOM } else { y - ROW_GAP + BOTTOM };
    Layout { cards, content_h, grid_x, grid_w }
}

/// A card's cover slots (its first three photos) by its look.
pub(crate) fn cover_slots(look: Look) -> Vec<Rect> {
    match look {
        Look::Photos => vec![Rect::new(0.0, 0.0, 318.0, COVER_H), Rect::new(322.0, 0.0, 158.0, 104.0), Rect::new(322.0, 108.0, 158.0, 104.0)],
        Look::Both => vec![Rect::new(0.0, 0.0, 158.0, COVER_H), Rect::new(162.0, 0.0, 158.0, 104.0), Rect::new(162.0, 108.0, 158.0, 104.0)],
        _ => Vec::new(),
    }
}

/// A card's blocks: each block's place in the cover and how many folders it stands for when it reads "+n folders"
/// (0: it is the folder at its place in the card's list). `n` is how many subfolders the card has.
pub(crate) fn block_slots(look: Look, n: usize) -> Vec<(Rect, usize)> {
    let plain = |r: Vec<Rect>| r.into_iter().map(|r| (r, 0)).collect::<Vec<_>>();
    // Three across: 157 + 4 + 157 + 5 + 157 (the boards' places, so the last edge is the cover's).
    let third = |i: usize, y: f32, h: f32| Rect::new([0.0, 161.0, 323.0][i], y, 157.0, h);
    let half = |i: usize, y: f32, h: f32| Rect::new([0.0, 242.0][i], y, 238.0, h);
    match look {
        Look::Both => {
            let x = 324.0;
            let w = 156.0;
            match n {
                0 => Vec::new(),
                1 => plain(vec![Rect::new(x, 0.0, w, COVER_H)]),
                2 => plain(vec![Rect::new(x, 0.0, w, 104.0), Rect::new(x, 108.0, w, 104.0)]),
                3 => plain(vec![Rect::new(x, 0.0, w, 68.0), Rect::new(x, 72.0, w, 68.0), Rect::new(x, 144.0, w, 68.0)]),
                _ => vec![(Rect::new(x, 0.0, w, 68.0), 0), (Rect::new(x, 72.0, w, 68.0), 0), (Rect::new(x, 144.0, w, 68.0), n - 2)],
            }
        }
        Look::Folders => match n {
            0 => Vec::new(),
            1 => plain(vec![Rect::new(0.0, 0.0, CARD_W, COVER_H)]),
            2 => plain(vec![half(0, 0.0, COVER_H), half(1, 0.0, COVER_H)]),
            3 => plain(vec![third(0, 0.0, COVER_H), third(1, 0.0, COVER_H), third(2, 0.0, COVER_H)]),
            4 => plain(vec![half(0, 0.0, 104.0), half(1, 0.0, 104.0), half(0, 108.0, 104.0), half(1, 108.0, 104.0)]),
            5 => plain(vec![third(0, 0.0, 104.0), third(1, 0.0, 104.0), third(2, 0.0, 104.0), half(0, 108.0, 104.0), half(1, 108.0, 104.0)]),
            _ => {
                let mut v: Vec<(Rect, usize)> = (0..6).map(|i| (third(i % 3, if i < 3 { 0.0 } else { 108.0 }, 104.0), 0)).collect();
                if n > 6 {
                    v[5].1 = n - 5;
                }
                v
            }
        },
        _ => Vec::new(),
    }
}

/// A block's own parts in a block `w` x `h`: the outline folder of a block with photos, or the small filled folders of
/// a block of folders (variant 7), the "+n" on them and the chevron.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct BlockParts {
    pub(crate) glyph: Rect,
    pub(crate) cells: Vec<Rect>,
    pub(crate) more_at: Rect,
    pub(crate) more_size: f32,
    pub(crate) chev: Rect,
}

/// The parts of one block: `kind` what its folder holds (`Kind` as [`kind_code`]), `cells` how many small folders it
/// shows and `more` how many more there are.
///
/// - The outline folder (a block with photos, or nothing viewable): as wide as the least of 64 px, 0.9 of the room above
///   the name and 0.4 of the block's width, 0.625 as tall (the drawing's proportion), centred in the room above the name.
/// - The small folders (variant 7, the owner's pick of 27 November 2026): their area's side is the least of 76 px,
///   0.85 of the room above the name and 0.53 of the block's width (the main session's rule); in the 76 px area each
///   is 35 x 28, the columns at 0 and 41, the rows at 4 and 45, scaled with the side. One sits in the middle, two side
///   by side, three two over one; four and more fill the two rows, with "+n" (SemiBold, 18 px at full size) on the
///   fourth's place for the rest. The area is centred across, and 3.5 px below the middle of the room above the name
///   (never into the name line). The chevron stands 6 px in from the block's right edge, centred on the area: 8 x 13
///   while the area is 60 px or more, else 6 x 10.
pub(crate) fn block_parts(w: f32, h: f32, kind: i32, cells: usize, more: usize) -> BlockParts {
    let room = (h - NAME_H).max(0.0);
    let mut parts = BlockParts::default();
    if kind == 4 {
        let a = folders_area(w, room);
        let s = a / 76.0;
        let x0 = (w - a) / 2.0;
        let y0 = ((room - a) / 2.0 + 3.5).min(h - 19.0 - a).max(0.0);
        let cell = |x: f32, y: f32| cell_in(x0, y0, s, x, y);
        parts.cells = match (cells, more) {
            (0, _) => Vec::new(),
            (1, 0) => vec![cell(21.0, 25.0)],
            (2, 0) => vec![cell(0.0, 25.0), cell(41.0, 25.0)],
            (3, 0) => vec![cell(0.0, 4.0), cell(41.0, 4.0), cell(21.0, 45.0)],
            (_, 0) => vec![cell(0.0, 4.0), cell(41.0, 4.0), cell(0.0, 45.0), cell(41.0, 45.0)],
            _ => vec![cell(0.0, 4.0), cell(41.0, 4.0), cell(0.0, 45.0)],
        };
        if more > 0 {
            parts.more_at = cell(41.0, 45.0);
            parts.more_size = 18.0 * s;
        }
        let (cw, ch) = if a >= 60.0 { (8.0, 13.0) } else { (6.0, 10.0) };
        parts.chev = Rect::new(w - 6.0 - cw, y0 + (a - ch) / 2.0, cw, ch);
    } else if kind != 0 {
        parts.glyph = outline_rect(w, room);
    }
    parts
}

fn outline_rect(w: f32, room: f32) -> Rect {
    let gw = 64.0_f32.min(0.9 * room).min(0.4 * w).max(0.0);
    let gh = 0.625 * gw;
    Rect::new((w - gw) / 2.0, (room - gh) / 2.0, gw, gh)
}

/// The side of a block of folders' area in a room `w` wide and `room` tall (variant 7): the least of 76 px, 0.85 of the
/// room's height and 0.53 of its width. Also the folders icon in a row's empty well (`FoldersWell`, folder_parts.slint).
pub(crate) fn folders_area(w: f32, room: f32) -> f32 {
    76.0_f32.min(0.85 * room).min(0.53 * w).max(0.0)
}

/// A small folder of a block of folders: the 76 px area's cell at (`x`, `y`), 35 x 28, with the area at (`x0`, `y0`)
/// scaled by `s`.
pub(crate) fn cell_in(x0: f32, y0: f32, s: f32, x: f32, y: f32) -> Rect {
    Rect::new(x0 + x * s, y0 + y * s, 35.0 * s, 28.0 * s)
}

/// The cloud on a block whose folder's photos are all only in the cloud (the owner, 29 November 2026, "4a"), in the
/// block, from its outline folder's place (`glyph`): the cloud glyph's 16-unit box (its outline 14.7 units across) at
/// 20/64 of the outline's width, so a 64 px outline holds the board's 18.4 px cloud; centred across the outline and on
/// its body under the tab (6.8 to 38.6 of the drawing's 38.6 units).
pub(crate) fn cloud_mark(glyph: Rect) -> Rect {
    let side = glyph.w * 20.0 / 64.0;
    let middle = glyph.y + glyph.h * (6.8 + 38.6) / 2.0 / 38.6;
    Rect::new(glyph.x + (glyph.w - side) / 2.0, middle - side / 2.0, side, side)
}

/// What a folder holds, as the page draws it (`FrontBlock.kind`): 0 not counted yet (or only in the cloud), 1 RAW,
/// 2 finished stills, 3 both, 4 only folders, 5 nothing viewable.
pub(crate) fn kind_code(kind: Kind) -> i32 {
    match kind {
        Kind::None => 0,
        Kind::Raw => 1,
        Kind::Finished => 2,
        Kind::Both => 3,
        Kind::OnlyFolders => 4,
        Kind::NothingViewable => 5,
    }
}

fn block_kind(b: &Block) -> i32 {
    if b.cloud || !b.counted { 0 } else { kind_code(b.kind) }
}

/// A card's count line, as worded (empty while it shows its name only, and on "No photos").
pub(crate) fn count_words(look: Look, photos: usize, folders: usize) -> String {
    match look {
        Look::Photos => tr_plural!(photos, "1 photo", "{n} photos"),
        Look::Folders => tr_plural!(folders, "1 folder", "{n} folders"),
        Look::Both if folders == 1 => tr_plural!(photos, "1 photo · 1 folder", "{n} photos · 1 folder"),
        Look::Both => tr_plural!(photos, "1 photo · {m} folders", "{n} photos · {m} folders", m = folders),
        Look::Name | Look::Empty | Look::Away => String::new(),
    }
}

/// The page's detail line: its folders, Falcon's own counted in (empty until the names are known).
pub(crate) fn detail_words(page: &Page) -> String {
    let n = page.folders + page.own_folders;
    if page.cards.is_empty() { String::new() } else { tr_plural!(n, "1 folder", "{n} folders") }
}

/// A cover slot's state as drawn (`FrontCover.state`) and its pixels when it has them.
fn slot_state(slot: Option<&Slot>) -> (i32, Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>) {
    match slot {
        None => (0, None),
        Some(Slot::Picture(p)) => match p.pixels() {
            Some(px) => (1, Some(px)),
            None => (0, None),
        },
        Some(Slot::CloudOnly) => (2, None),
        Some(Slot::Failed) => (3, None),
        Some(Slot::NoPhoto) => (4, None),
    }
}

/// An image is kept by the picture's own pixels: the same pixels (the same buffer) need no new image.
type ImageKey = usize;

fn pixels_key(px: &slint::SharedPixelBuffer<slint::Rgba8Pixel>) -> ImageKey {
    px.as_bytes().as_ptr() as usize
}

/// Everything a card's row draws, in plain values: a row is written again only when this changed.
#[derive(Clone, Debug, PartialEq)]
struct Sig {
    at: [u32; 4],
    look: Look,
    name: String,
    photos: usize,
    folders: usize,
    cloud_cover: bool,
    covers: Vec<(i32, ImageKey)>,
    blocks: Vec<(String, i32, Vec<i32>, usize, bool)>,
    marks: Option<(MarksSig, usize, usize)>,
    /// The marks bar's room (its buckets, [`marks_room`]): the bar is thinned to it, so a new display scale writes it.
    slots: usize,
}

/// A card's marks in its signature: the same list (the folder facts share it) is the same marks without a look at
/// them; another list is compared mark by mark, so marks sent again unchanged (a folder asked again for its covers
/// sends its kept marks again, read anew) write no card (LAG7).
#[derive(Clone, Debug)]
struct MarksSig(std::sync::Arc<[crate::folder_facts::Mark]>);

impl PartialEq for MarksSig {
    fn eq(&self, other: &Self) -> bool {
        if std::sync::Arc::ptr_eq(&self.0, &other.0) {
            return true;
        }
        #[cfg(test)]
        note(|w| w.compared += self.0.len().min(other.0.len()));
        self.0 == other.0
    }
}

fn sig(card: &Card, at: Rect, slots: usize) -> Sig {
    let look = look(card);
    Sig {
        at: [at.x.to_bits(), at.y.to_bits(), at.w.to_bits(), at.h.to_bits()],
        look,
        name: card.name.clone(),
        photos: card.photos,
        folders: card.folders,
        cloud_cover: card.photos_all_online_only,
        covers: card.covers.iter().map(|s| { let (st, px) = slot_state(s.as_ref()); (st, px.as_ref().map_or(0, pixels_key)) }).collect(),
        blocks: card.blocks.iter().map(|b| (b.name.clone(), block_kind(b), b.cells.iter().map(|&k| kind_code(k)).collect(), b.more, b.cloud || b.photos_all_online_only)).collect(),
        // No marks known and an empty marks list draw the same bar: the first answer for a folder with no marks is
        // not a change.
        marks: card
            .marks
            .as_ref()
            .filter(|m| !m.positions.is_empty() || m.picks > 0 || m.rejects > 0)
            .map(|m| (MarksSig(m.positions.clone()), m.picks, m.rejects)),
        slots,
    }
}

fn own_code(own: Own) -> i32 {
    match own {
        Own::Ordinary => 0,
        Own::Picks => 1,
        Own::Rejected => 2,
        Own::Export => 3,
    }
}

/// The view of one open front page.
struct View {
    folder: PathBuf,
    feeder: Feeder,
    model: Rc<VecModel<ui::FrontCard>>,
    /// Which of the page's cards the window holds now, and what each of them drew.
    rows: crate::window_rows::Rows<Sig>,
    /// The cards in view at the last layout (their places in the page's list, in order), and the marks bar's room for
    /// marks it was written with.
    in_view: Vec<usize>,
    slots: usize,
    /// The images made for the held cards' covers, by (card, slot), with the pixels they were made from.
    images: HashMap<(usize, usize), (ImageKey, Image)>,
    layout: Layout,
    /// The page's width, its view's height and its scroll place at the last layout.
    seen: (f32, f32, f32, f32),
    /// The feeder's model changed since the last layout.
    dirty: bool,
    /// A scroll place to restore after Back, and the place last set for it (the person's own scroll ends it).
    restore: Option<f32>,
    restore_set: Option<f32>,
}

impl View {
    fn new(app: &ui::MainWindow, facts: &FolderFacts, folder: PathBuf) -> Self {
        let model = Rc::new(VecModel::default());
        app.set_front_cards(ModelRc::from(model.clone()));
        View {
            feeder: Feeder::open(facts, folder.clone()),
            folder,
            model,
            rows: crate::window_rows::Rows::default(),
            in_view: Vec::new(),
            slots: 0,
            images: HashMap::new(),
            layout: Layout::default(),
            seen: (-1.0, -1.0, -1.0, -1.0),
            dirty: true,
            restore: None,
            restore_set: None,
        }
    }

    /// Parked for Back: nothing of it on screen (the feeder lets its pictures go), its cards and layout kept.
    fn park(mut self) -> Self {
        self.feeder.set_on_screen(&[]);
        self.model.set_vec(Vec::new());
        self.images.clear();
        self.rows.forget();
        self.in_view.clear();
        self.seen = (-1.0, -1.0, -1.0, -1.0);
        self.dirty = true;
        self.restore = None;
        self.restore_set = None;
        self
    }
}

/// What the page did to the window since the thread began (the tests' bounds): cards made (rows added to the window's
/// list, a whole write's rows included), cards written in place, whole writes, images made from pixels, and the marks
/// the made and written cards carry; and the marks looked at one by one to tell whether a card's marks changed.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Work {
    pub(crate) made: usize,
    pub(crate) written: usize,
    pub(crate) whole: usize,
    pub(crate) images: usize,
    pub(crate) marks: usize,
    pub(crate) compared: usize,
}

#[cfg(test)]
thread_local! {
    static WORK: std::cell::Cell<Work> = std::cell::Cell::new(Work::default());
}

#[cfg(test)]
pub(crate) fn work() -> Work {
    WORK.with(std::cell::Cell::get)
}

#[cfg(test)]
fn note(f: impl FnOnce(&mut Work)) {
    WORK.with(|w| {
        let mut v = w.get();
        f(&mut v);
        w.set(v);
    });
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
    /// The pages left while the Back and Forward chain (`front_nav`) holds them, the oldest first, one a folder.
    static PARKED: RefCell<Vec<View>> = const { RefCell::new(Vec::new()) };
}

/// The page's folder as the window names it (none while no front page's folder is accepted).
fn page_folder(app: &ui::MainWindow) -> Option<PathBuf> {
    let f = app.get_front_page_folder();
    (!f.is_empty()).then(|| PathBuf::from(f.as_str()))
}

/// Whether the page's feeder still has work or answers to drain (the tick's list of live work).
pub(crate) fn pending() -> bool {
    VIEW.with(|v| v.try_borrow().ok().is_some_and(|v| v.as_ref().is_some_and(|v| v.feeder.pending())))
}

/// Whether a page's feeder is open, and for which folder (for the tests).
#[cfg(test)]
pub(crate) fn open_folder() -> Option<PathBuf> {
    VIEW.with(|v| v.borrow().as_ref().map(|v| v.folder.clone()))
}

/// The folders of the pages kept for Back, the oldest first (for the tests).
#[cfg(test)]
pub(crate) fn parked_folders() -> Vec<PathBuf> {
    PARKED.with(|p| p.borrow().iter().map(|v| v.folder.clone()).collect())
}

/// Once a tick (the frame tick, after the title bar's row): open, park, put back or drop the feeder for the window's
/// front page (`front`: the Back record, `front_nav`), take a scroll place to restore after Back, drain the feeder and
/// write what changed.
pub(crate) fn tick(app: &ui::MainWindow, facts: &FolderFacts, front: &RefCell<front_nav::State>, activated: bool) {
    VIEW.with(|cell| PARKED.with(|parked| {
        let (Ok(mut slot), Ok(mut parked)) = (cell.try_borrow_mut(), parked.try_borrow_mut()) else { return };
        let folder = page_folder(app);
        let changed = slot.as_ref().map(|v| &v.folder) != folder.as_ref();
        // The Back record's places, read only while the page changes or a page is kept.
        let places: Vec<PathBuf> = if changed || !parked.is_empty() {
            front.borrow().history.folders().map(Path::to_path_buf).collect()
        } else {
            Vec::new()
        };
        let mut restored = None;
        if changed {
            if let Some(old) = slot.take() {
                app.set_front_cards(ModelRc::default());
                app.set_front_detail("".into());
                // Left while the chain holds it: kept for Back and Forward.
                if places.contains(&old.folder) {
                    // One kept page a folder: the page just left is the newest of it.
                    parked.retain(|v| v.folder != old.folder);
                    parked.push(old.park());
                }
            }
            if let Some(folder) = folder {
                app.set_front_scroll_y(0.0);
                // Put back only by Back or Forward (a scroll place to restore is waiting), and asked again: the cards
                // stand as they were left and fresh facts replace them in place. Any other open of a kept folder (the
                // title bar's row, its menu: no place waits) builds the page fresh, and the kept one goes: the page
                // shown now is the one kept when it is left.
                restored = front.borrow_mut().take_restored_scroll();
                let kept = restored.and_then(|_| parked.iter().rposition(|v| v.folder == folder));
                *slot = Some(match kept {
                    Some(i) => {
                        let mut view = parked.remove(i);
                        view.feeder.reopen();
                        app.set_front_cards(ModelRc::from(view.model.clone()));
                        view
                    }
                    None => {
                        parked.retain(|v| v.folder != folder);
                        View::new(app, facts, folder)
                    }
                });
            }
        }
        // Only the pages the chain still holds stay kept.
        parked.retain(|v| places.contains(&v.folder));
        let Some(view) = slot.as_mut() else { return };
        if activated && !changed && app.get_front_page_open() && !view.feeder.pending() {
            view.feeder.reopen();
        }
        if let Some(place) = restored.or_else(|| front.borrow_mut().take_restored_scroll()) {
            view.restore = Some(place);
            view.restore_set = None;
        }
        view.dirty |= view.feeder.tick();
        if view.dirty || view.restore.is_some() {
            view.refresh(app);
        }
    }));
}

/// Once a frame, before it is drawn: lay the page out again when its width, its height or its scroll place changed.
/// One check and nothing else while no front page is open.
pub(crate) fn before_render(app: &ui::MainWindow) {
    VIEW.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else { return };
        if let Some(view) = slot.as_mut() {
            if view.seen != frame_facts(app) || view.slots != marks_room(app) {
                view.refresh(app);
            }
        }
    });
}

/// The page's width, its view's height, its scroll place (px down from its top) and whether it is shown at all.
fn frame_facts(app: &ui::MainWindow) -> (f32, f32, f32, f32) {
    (app.get_stage_w(), app.get_stage_h(), -app.get_front_scroll_y(), if app.get_front_page_open() { 1.0 } else { 0.0 })
}

/// The marks bar's room for marks at the window's display scale: one for every two device pixels of the card's width
/// (240 at 100 %, 360 at 150 %).
fn marks_room(app: &ui::MainWindow) -> usize {
    (CARD_W * app.window().scale_factor() / 2.0).ceil().max(1.0) as usize
}

impl View {
    fn refresh(&mut self, app: &ui::MainWindow) {
        // The feeder's facts changed since the last write (or the page is new): every card held is looked at again.
        let facts = std::mem::take(&mut self.dirty);
        let (width, view_h, mut scroll, shown) = frame_facts(app);
        let page = self.feeder.model();
        let looks: Vec<Look> = page.cards.iter().map(look).collect();
        let placed = std::mem::replace(&mut self.layout, layout(width, &looks));
        let l = &self.layout;
        if app.get_front_content_h() != l.content_h { app.set_front_content_h(l.content_h); }
        if app.get_front_grid_x() != l.grid_x { app.set_front_grid_x(l.grid_x); }
        if app.get_front_grid_w() != l.grid_w { app.set_front_grid_w(l.grid_w); }
        // The grid's width is its real one once the cards are known (before, it is one card's).
        let known = !page.cards.is_empty();
        if app.get_front_room_known() != known { app.set_front_room_known(known); }
        let detail = detail_words(page);
        if app.get_front_detail().as_str() != detail { app.set_front_detail(detail.into()); }
        // After Back: the place before the person entered a card, within the page as laid out now, until they scroll
        // (the page's place is not the one set last) or every card is counted.
        if let Some(target) = self.restore {
            if self.restore_set.is_some_and(|set| (set - scroll).abs() > 0.5) {
                self.restore = None;
            } else {
                let place = target.min((l.content_h - view_h).max(0.0)).max(0.0);
                if (place - scroll).abs() > 0.5 { app.set_front_scroll_y(-place); }
                scroll = place;
                self.restore_set = Some(place);
                if !self.feeder.pending() { self.restore = None; }
            }
        }
        // A place past the page's end (the page got shorter than the place, or the view taller): the end.
        let end = (l.content_h - view_h).max(0.0);
        if scroll > end + 0.5 {
            app.set_front_scroll_y(-end);
            scroll = end;
        }
        self.seen = (width, view_h, scroll, shown);
        // The cards the window holds: those within one view's height above the view and two below it; the cards in
        // view, for the feeder.
        let near = |r: &Rect| r.y + r.h >= scroll - view_h && r.y <= scroll + 2.0 * view_h;
        let first = l.cards.iter().position(near).unwrap_or(l.cards.len());
        let last = l.cards.iter().rposition(near).map_or(first, |i| i + 1).max(first);
        let range = first..last;
        let in_view: Vec<usize> = if shown > 0.0 {
            range.clone().filter(|&i| { let r = &l.cards[i]; r.y + r.h > scroll && r.y < scroll + view_h }).collect()
        } else {
            Vec::new()
        };
        let on_screen: Vec<PathBuf> = in_view.iter().map(|&i| page.cards[i].path.clone()).collect();
        // The feeder hears first which cards are in view: a card that left the view lets its pixels go there before its
        // row is looked at again below (it keeps them only while the folder facts keep them).
        self.feeder.set_on_screen(&on_screen);
        let page = self.feeder.model();
        let slots = marks_room(app);
        // Every card held is looked at again after new facts, a new marks bar's room or a new list of cards; otherwise
        // only a card whose place changed or that came into view or left it.
        let all = facts || slots != self.slots || placed.cards.len() != self.layout.cards.len();
        self.slots = slots;
        let was_in_view = std::mem::replace(&mut self.in_view, in_view);
        let (cards, rects, now_in_view) = (&page.cards, &self.layout.cards, &self.in_view);
        let stale = |i: usize| {
            all || placed.cards.get(i) != rects.get(i) || was_in_view.binary_search(&i).is_ok() != now_in_view.binary_search(&i).is_ok()
        };
        self.images.retain(|(i, _), _| range.contains(i));
        let images = &mut self.images;
        let _moved = self.rows.write(&self.model, range, stale, |i| sig(&cards[i], rects[i], slots), |i, _| front_card(&cards[i], rects[i], i, images, slots));
        #[cfg(test)]
        note(|w| {
            w.made += _moved.made;
            w.written += _moved.written;
            w.whole += usize::from(_moved.whole && _moved.dropped > 0);
        });
    }
}

/// One card's row for the window.
fn front_card(card: &Card, at: Rect, index: usize, images: &mut HashMap<(usize, usize), (ImageKey, Image)>, slots: usize) -> ui::FrontCard {
    let look = look(card);
    let (bar_y, button_y) = bar_and_button(look);
    let row = card_row(card, at, look, 1.0, (bar_y, button_y), slots, |s, px| match px {
        Some(px) => {
            let key = pixels_key(&px);
            match images.get(&(index, s)) {
                Some((k, img)) if *k == key => img.clone(),
                _ => {
                    #[cfg(test)]
                    note(|w| w.images += 1);
                    let img = Image::from_rgba8(px);
                    images.insert((index, s), (key, img.clone()));
                    img
                }
            }
        }
        None => {
            images.remove(&(index, s));
            Image::default()
        }
    });
    #[cfg(test)]
    note(|w| w.marks += row.line.marks.row_count());
    row
}

/// A folder's card as the window draws it (`FrontCard`), the front page's and a pinned folder's alike: `look` as the
/// surface decides it, everything in the cover at `scale` (1 the front page; [`PIN_SCALE`] a pinned folder), the marks
/// bar's and the button's tops (`bar_button`, -1: none), `slots` the marks bar's room for marks, and `picture` the image
/// for a cover slot's pixels (the surface keeps its images its own way).
pub(crate) fn card_row(
    card: &Card,
    at: Rect,
    look: Look,
    scale: f32,
    bar_button: (f32, f32),
    slots: usize,
    mut picture: impl FnMut(usize, Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>>) -> Image,
) -> ui::FrontCard {
    let (bar_y, button_y) = bar_button;
    let mut covers = Vec::new();
    for (s, mut r) in cover_slots(look).into_iter().enumerate() {
        let (state, pixels) = if card.photos_all_online_only {
            // Keep the large slot's glyph size and place it in the middle of the whole cover.
            r.x = (CARD_W - r.w) / 2.0;
            (2, None)
        } else {
            slot_state(card.covers[s].as_ref())
        };
        let image = picture(s, pixels);
        if !card.photos_all_online_only || s == 0 {
            covers.push(ui::FrontCover { at: r.scaled(scale).ui(), state, picture: image });
        }
    }
    let blocks: Vec<ui::FrontBlock> = block_slots(look, card.blocks.len())
        .into_iter()
        .enumerate()
        .map(|(i, (r, plus))| {
            if plus > 0 {
                return ui::FrontBlock { at: r.scaled(scale).ui(), plus: i32::try_from(plus).unwrap_or(i32::MAX), ..Default::default() };
            }
            let b = &card.blocks[i];
            let kind = block_kind(b);
            let cells = if kind == 4 { b.cells.len() } else { 0 };
            let more = if kind == 4 { b.more } else { 0 };
            // The parts are worked out at the card's full size and scaled with it, so the two thirds is exactly the
            // 480 px card's cover made smaller.
            let mut p = block_parts(r.w, r.h, kind, cells, more);
            if b.cloud { p.glyph = outline_rect(r.w, (r.h - NAME_H).max(0.0)); }
            let cloud = if (b.cloud || b.photos_all_online_only) && p.glyph.w > 0.0 { cloud_mark(p.glyph) } else { Rect::default() };
            ui::FrontBlock {
                name: b.name.as_str().into(),
                path: b.path.display().to_string().into(),
                at: r.scaled(scale).ui(),
                kind,
                plus: 0,
                glyph: p.glyph.scaled(scale).ui(),
                cloud: cloud.scaled(scale).ui(),
                cells: ModelRc::new(VecModel::from(
                    p.cells.iter().zip(&b.cells).map(|(c, &k)| ui::FrontCell { at: c.scaled(scale).ui(), kind: kind_code(k) }).collect::<Vec<_>>(),
                )),
                more: i32::try_from(more).unwrap_or(i32::MAX),
                more_at: p.more_at.scaled(scale).ui(),
                more_size: p.more_size * scale,
                chev: p.chev.scaled(scale).ui(),
            }
        })
        .collect();
    let marks = card.marks.as_ref();
    let line = ui::FolderLine {
        name: card.name.as_str().into(),
        path: card.path.display().to_string().into(),
        readable: card.readable,
        counted: card.counted,
        photos: i32::try_from(card.photos).unwrap_or(i32::MAX),
        folders: i32::try_from(card.folders).unwrap_or(i32::MAX),
        kind: match card.kind { Kind::Raw => 1, Kind::Finished => 2, Kind::Both => 3, _ => 0 },
        own: own_code(card.own),
        marks: ModelRc::new(VecModel::from(marks.map(|m| crate::row_menu::thin(&m.positions, slots)).unwrap_or_default())),
        picks: marks.map_or(0, |m| i32::try_from(m.picks).unwrap_or(i32::MAX)),
        rejects: marks.map_or(0, |m| i32::try_from(m.rejects).unwrap_or(i32::MAX)),
        cloud: card.cloud,
        ..Default::default()
    };
    ui::FrontCard {
        line,
        at: at.ui(),
        look: look as i32,
        count: count_words(look, card.photos, card.folders).into(),
        covers: ModelRc::new(VecModel::from(covers)),
        blocks: ModelRc::new(VecModel::from(blocks)),
        bar_y,
        button_y,
    }
}

// ── THE PINNED FOLDERS ON THE START SCREEN ──────────────────────────────────────────────────────────────────────────
// (the owner, 29 November 2026, to the sketches "1c, 2a, 3b, 4a", and message 618: the marks bar included). A pinned
// folder is the front page's card at two thirds: 320 wide, the cover 141.3 tall with everything in it scaled, the name
// line at its own size (28 px under the cover, as on the front page), the marks bar under it when the folder has photos
// of its own (34 px under the cover, the card 8 px taller), no pair of "Show all" buttons. The cards wrap into rows of as
// many as fit with 35 px at each side, 18 px apart across and down, each row centred, each as tall as its tallest item;
// the "+" (a third of a card wide, as tall as a cover) is always the last item. `pinned_folders/screen.rs` lays them out
// with these and writes them.

/// A pinned folder's card's scale, width and cover height.
pub(crate) const PIN_SCALE: f32 = 2.0 / 3.0;
pub(crate) const PIN_W: f32 = CARD_W * PIN_SCALE;
pub(crate) const PIN_COVER_H: f32 = COVER_H * PIN_SCALE;
/// The gap between the cards across and down, and the least room at each side.
pub(crate) const PIN_GAP: f32 = 18.0;
pub(crate) const PIN_SIDE: f32 = 35.0;
/// The "+": a third of a card wide, as tall as a cover.
pub(crate) const PLUS_W: f32 = PIN_W / 3.0;

/// What a pinned folder's card shows: as on the front page, or [`Look::Away`] once the folder is known not to answer.
pub(crate) fn pinned_look(card: &Card) -> Look {
    if card.availability_known && !card.readable {
        Look::Away
    } else {
        look(card)
    }
}

/// The marks bar's top on a pinned folder's card (-1: none): on a folder with photos of its own, as far under the cover
/// as on the front page's card.
pub(crate) fn pinned_bar(look: Look) -> f32 {
    match look {
        Look::Photos | Look::Both => PIN_COVER_H + (BAR_Y - COVER_H),
        _ => -1.0,
    }
}

/// A pinned folder's card's height: the cover and the name line, or down to the marks bar's foot.
pub(crate) fn pinned_card_height(look: Look) -> f32 {
    let bar = pinned_bar(look);
    if bar >= 0.0 {
        bar + (card_height(Look::Photos) - BAR_Y)
    } else {
        PIN_COVER_H + (card_height(Look::Name) - COVER_H)
    }
}

/// How many items a row holds in a screen `width` wide: as many 320 px cards, 18 px apart, as leave 35 px at each side;
/// one at the least. The "+" takes an item's place.
pub(crate) fn pinned_columns(width: f32) -> usize {
    (((width - 2.0 * PIN_SIDE + PIN_GAP) / (PIN_W + PIN_GAP)).floor() as usize).max(1)
}

/// The rows laid out: each card's place and the "+"'s, under the rows' top, and the rows' whole height.
#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct PinnedLayout {
    pub(crate) cards: Vec<Rect>,
    pub(crate) plus: Rect,
    pub(crate) rows_h: f32,
}

/// The rows: the cards (`looks`, in pin order) and then the "+", [`pinned_columns`] items a row, each row centred, as
/// tall as its tallest item, the rows 18 px apart. Each item's left edge and each row's top on a whole px.
pub(crate) fn pinned_layout(width: f32, looks: &[Look]) -> PinnedLayout {
    let cols = pinned_columns(width);
    let n = looks.len() + 1;
    let size = |k: usize| if k < looks.len() { (PIN_W, pinned_card_height(looks[k])) } else { (PLUS_W, PIN_COVER_H) };
    let mut out = PinnedLayout { cards: Vec::with_capacity(looks.len()), ..Default::default() };
    let mut y = 0.0_f32;
    for start in (0..n).step_by(cols) {
        let row = start..(start + cols).min(n);
        let row_w = row.clone().map(|k| size(k).0).sum::<f32>() + (row.len() - 1) as f32 * PIN_GAP;
        let row_h = row.clone().map(|k| size(k).1).fold(0.0, f32::max);
        let mut x = ((width - row_w) / 2.0).floor();
        for k in row {
            let (w, h) = size(k);
            let place = Rect::new(x, y, w, h);
            if k < looks.len() {
                out.cards.push(place);
            } else {
                out.plus = place;
            }
            x = (x + w + PIN_GAP).floor();
        }
        out.rows_h = y + row_h;
        y = (y + row_h + PIN_GAP).floor();
    }
    out
}

/// The "+"'s dashed outline in its own px (`w` x `h`), as path commands: a rounded rectangle of radius 4 with its 1.5 px
/// line inside the edge (the line's middle 0.75 px in), dashes 6 px and gaps 5 px along it, from the top edge's
/// straight start, clockwise; each dash a path of its own, straight along the sides and round along the corners.
pub(crate) fn plus_dashes(w: f32, h: f32) -> String {
    use std::f32::consts::FRAC_PI_2;
    use std::fmt::Write;
    let inset = 0.75_f32;
    let r = 4.0 - inset;
    let (l, t, rt, b) = (inset, inset, w - inset, h - inset);
    // The outline's pieces in order: (start, end) of a straight piece, or a corner's centre and its start angle.
    enum Piece {
        Line((f32, f32), (f32, f32)),
        Arc((f32, f32), f32),
    }
    let pieces = [
        Piece::Line((l + r, t), (rt - r, t)),
        Piece::Arc((rt - r, t + r), -FRAC_PI_2),
        Piece::Line((rt, t + r), (rt, b - r)),
        Piece::Arc((rt - r, b - r), 0.0),
        Piece::Line((rt - r, b), (l + r, b)),
        Piece::Arc((l + r, b - r), FRAC_PI_2),
        Piece::Line((l, b - r), (l, t + r)),
        Piece::Arc((l + r, t + r), 2.0 * FRAC_PI_2),
    ];
    let length = |p: &Piece| match p {
        Piece::Line(a, z) => ((z.0 - a.0).powi(2) + (z.1 - a.1).powi(2)).sqrt(),
        Piece::Arc(..) => r * FRAC_PI_2,
    };
    let at = |p: &Piece, d: f32| match p {
        Piece::Line(a, z) => {
            let f = if length(p) > 0.0 { d / length(p) } else { 0.0 };
            (a.0 + (z.0 - a.0) * f, a.1 + (z.1 - a.1) * f)
        }
        Piece::Arc(c, a0) => (c.0 + r * (a0 + d / r).cos(), c.1 + r * (a0 + d / r).sin()),
    };
    let total: f32 = pieces.iter().map(length).sum();
    let mut out = String::new();
    let mut s = 0.0_f32;
    while s < total {
        let e = (s + 6.0).min(total);
        let mut from = 0.0_f32;
        let mut started = false;
        for p in &pieces {
            let len = length(p);
            let to = from + len;
            if to > s && from < e {
                if !started {
                    let (x, y) = at(p, s - from);
                    let _ = write!(out, "M {x:.2} {y:.2} ");
                    started = true;
                }
                let (x, y) = at(p, e.min(to) - from);
                match p {
                    Piece::Line(..) => { let _ = write!(out, "L {x:.2} {y:.2} "); }
                    Piece::Arc(..) => { let _ = write!(out, "A {r:.2} {r:.2} 0 0 1 {x:.2} {y:.2} "); }
                }
            }
            from = to;
        }
        s += 11.0;
    }
    out.trim_end().to_string()
}

/// The page's scroll bar's rectangle in the window, for the resize zone's hole (`roll_bar_hole.rs`): `[right edge, top,
/// height]` of the page, or none while no page is shown or the whole page is in view. The start screen scrolls with the
/// same bar at the same place: while its pinned folders do not fit, the column is its.
pub(crate) fn bar_column(app: &ui::MainWindow) -> Option<[f64; 3]> {
    let page = app.get_front_page_open() && app.get_front_content_h() > app.get_stage_h();
    let start = app.get_start_screen_shown() && !app.get_front_page_open() && app.get_pinned_content_h() > app.get_stage_h();
    if !page && !start {
        return None;
    }
    Some([f64::from(app.get_front_view_x() + app.get_stage_w()), f64::from(app.get_front_view_y()), f64::from(app.get_stage_h())])
}

#[cfg(test)]
#[path = "front_page_view_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "front_page_pair_tests.rs"]
mod pair_tests;
#[cfg(test)]
#[path = "front_page_wiring_tests.rs"]
mod wiring_tests;
#[cfg(test)]
#[path = "front_page_scroll_tests.rs"]
mod scroll_tests;

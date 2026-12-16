//! The Library's current photo and its keys (register LB30 A, the owner, 15 November 2026: "arrow keys in the roll
//! move the blue outline"; 18 November 2026: "go for the keys"). Only while the Library is shown. Nothing is drawn
//! here.
//!
//! - **The current photo** ([`Current`]): ONE photo of the roll carries the outline (the drawing's 2 px line inside
//!   the cell's edge). The roll's own pass draws it: `RollView::render` hands `Picture::draw` the photo, and `draw`
//!   sets the pass's `current` flag on that photo's tile alone. It is a PHOTO, never a rank or a place, so it keeps
//!   its photo through every new snapshot (dates settling, the helper-folders option, another tile size or width, a
//!   roll kept while the photo view is shown). Which photo:
//!   - the Library entered while a photo is showing: that photo, the one the roll stands at (`roll_stand`'s target),
//!     from the snapshot that has it (no outline while its folder has not arrived);
//!   - a roll that starts at its top: its first photo; while the roll still holds its top (nobody moved it) that is
//!     whichever photo is first now, as the roll's place follows its top; from the person's first move on it is
//!     that photo;
//!   - its photo leaves the roll (the option hides its folder): the next photo after it in the order it was in that
//!     the roll still has, else the nearest one before; an empty roll has none.
//! - **The keys** ([`Key`], [`wire`]): the interface's key ladder (`keys`, main_window.slint) hands them over through
//!   `roll-key` while the Library is shown, plain (no modifier), while nothing modal and no menu is open and no
//!   shortcut is being captured. Left and Right: the photo before and after in the roll's order, across rows and slices; Up and
//!   Down: the layout seam's answer (`RollLayout::step`); Home and End: the first and the last photo. A key that cannot
//!   move does nothing (no wrap). Enter opens the current photo through the click's own path (`roll_open::wire`'s
//!   answer): the same snapshot and rank a click on its tile gives.
//! - **Just enough** ([`just_enough`]): after a key has moved the outline, the roll moves the least that puts the
//!   tile wholly between the upper padding (`TOP_PAD`) and the lower one (the roll's room after its last row,
//!   `roll_view::end_pad`: `END_PAD`, more while the levels stand above the bar), and not at all when it is there
//!   already. At once (the roll's own moves have no animation), from the photo the outline is on, also when the person
//!   scrolled it out of view. The move is the person's: the roll's target is dropped (`RollView::key`).
use crate::{
    head_service::PhotoKey,
    roll_layout::{Arrow, Rect, RollLayout},
    roll_model::RollSnapshot,
    roll_open::Open,
    roll_stand::Target,
    roll_view::{RollView, TOP_PAD},
    ui::MainWindow,
};
use std::{cell::RefCell, rc::Rc};

/// The keys of the roll, as the key ladder numbers them (`roll-key-of`, main_window.slint).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Enter,
}

impl Key {
    pub(crate) fn from_code(code: i32) -> Option<Self> {
        Some(match code {
            0 => Self::Left,
            1 => Self::Right,
            2 => Self::Up,
            3 => Self::Down,
            4 => Self::Home,
            5 => Self::End,
            6 => Self::Enter,
            _ => return None,
        })
    }
}

/// Which photo carries the outline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Current {
    /// The roll's first photo, whichever it is now (while the roll holds its top).
    #[default]
    First,
    /// The photo the roll's target names, from the snapshot that has it.
    Aimed,
    Photo(PhotoKey),
}

impl Current {
    /// The current photo when the roll's target is set (`RollView::frame`: the entry, a jump while shown, a folder dropped).
    pub(crate) fn aimed(target: &Target) -> Self {
        if matches!(target, Target::Photo(_)) { Self::Aimed } else { Self::First }
    }
    /// The outlined tile's rank in `snapshot` (`None`: no tile carries the outline).
    pub(crate) fn rank(self, snapshot: &RollSnapshot) -> Option<usize> {
        match self {
            Self::First => (!snapshot.order.photos.is_empty()).then_some(0),
            Self::Aimed => None,
            Self::Photo(photo) => snapshot.order.ranks.get(&photo).copied(),
        }
    }
    /// The outlined photo in `snapshot` (what `Picture::draw` is given).
    pub(crate) fn photo(self, snapshot: &RollSnapshot) -> Option<PhotoKey> {
        self.rank(snapshot).map(|rank| snapshot.order.photos[rank])
    }
    /// Once a frame, with the snapshot the frame enters (`new`), the one shown before it (`old`) and the roll's
    /// target as it stands after the frame put the roll there. A hash lookup, unless the photo has left the roll.
    pub(crate) fn follow(&mut self, target: &Target, old: Option<&RollSnapshot>, new: &RollSnapshot) {
        if *self == Self::Aimed {
            *self = match target.photo() {
                Some(Some(photo)) if new.order.ranks.contains_key(&photo) => Self::Photo(photo),
                Some(_) => return, // its folder has not arrived yet
                None => Self::First, // no photo to find (none of that name, or the person moved the roll first)
            };
        }
        if *self == Self::First {
            if matches!(target, Target::Top) {
                return;
            }
            // The roll no longer holds its top: the outline stays on the photo it is on (the shown snapshot's first).
            let Some(&photo) = old.and_then(|old| old.order.photos.first()).or(new.order.photos.first()) else { return };
            *self = Self::Photo(photo);
        }
        if let Self::Photo(photo) = *self {
            if !new.order.ranks.contains_key(&photo) {
                *self = old.and_then(|old| neighbour(photo, old, new)).map_or(Self::First, Self::Photo);
            }
        }
    }
}

/// The photo after `photo` in `old`'s order that `new` still has, else the nearest one before it.
fn neighbour(photo: PhotoKey, old: &RollSnapshot, new: &RollSnapshot) -> Option<PhotoKey> {
    let at = *old.order.ranks.get(&photo)?;
    let photos = &old.order.photos;
    photos[at + 1..].iter().chain(photos[..at].iter().rev()).find(|p| new.order.ranks.contains_key(p)).copied()
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    /// Nothing: the key cannot move, or there is no current photo.
    Stays,
    /// The outline went to this rank.
    Moved(usize),
    /// Enter: open the photo of this rank.
    Open(usize),
}

/// A key on `snapshot` (the shown one), from the current photo.
pub(crate) fn press(current: &mut Current, snapshot: &RollSnapshot, key: Key) -> Press {
    let photo = current.photo(snapshot);
    let (at, count) = (photo.and_then(|p| snapshot.item_for(p)), snapshot.item_count());
    let arrow = |arrow| at.and_then(|rank| snapshot.layout.step(rank, arrow));
    let to = match key {
        Key::Enter => return current.rank(snapshot).map_or(Press::Stays, Press::Open),
        Key::Left => arrow(Arrow::Left),
        Key::Right => arrow(Arrow::Right),
        Key::Up => arrow(Arrow::Up),
        Key::Down => arrow(Arrow::Down),
        Key::Home => (count > 0).then_some(0),
        Key::End => count.checked_sub(1),
    };
    match to.filter(|&to| Some(to) != at && to < count) {
        Some(to) => {
            let photo = snapshot.card_groups().and_then(|groups| groups.groups.get(to))
                .and_then(|group| group.covers.first().copied())
                .or_else(|| snapshot.photo_for_item(to));
            let Some(photo) = photo else { return Press::Stays };
            *current = Current::Photo(photo);
            Press::Moved(snapshot.order.ranks[&photo])
        }
        None => Press::Stays,
    }
}

/// Where the roll must stand for `tile` (the layout's own rectangle) to be wholly between the upper and the lower
/// padding (`end`, `roll_view::end_pad`) of a view `view` px high, moving the least from `pos`; kept inside the roll's
/// ends (`total` high). `None`:
/// it is already (the roll does not move). Positions count from `TOP_PAD` above the layout, as `RollView`'s does. A
/// tile taller than the room between the paddings is put at the upper one.
pub(crate) fn just_enough(tile: Rect, pos: f64, view: f64, total: f64, end: f64) -> Option<f64> {
    let top = tile.y + TOP_PAD - pos; // the tile's upper edge below the view's
    let to = if top < TOP_PAD {
        tile.y
    } else if top + tile.h > view - end {
        (tile.y + tile.h + TOP_PAD + end - view).min(tile.y)
    } else {
        return None;
    };
    Some(to.clamp(0.0, (total - view).max(0.0))).filter(|&to| to != pos)
}

/// Wires the key ladder's `roll-key` to the view (once, where the view is made). `open` is the click's way into the
/// opening engine (`roll_open::wire`'s answer).
pub(crate) fn wire(app: &MainWindow, roll: &Rc<RefCell<RollView>>, open: Open) {
    use slint::ComponentHandle;
    let (aw, roll) = (app.as_weak(), roll.clone());
    app.on_roll_key(move |code| {
        let (Some(app), Some(key)) = (aw.upgrade(), Key::from_code(code)) else { return };
        let asked = roll.try_borrow_mut().ok().and_then(|mut view| view.key(&app, key));
        if let Some((snapshot, rank)) = asked {
            open(snapshot, rank);
        }
    });
}

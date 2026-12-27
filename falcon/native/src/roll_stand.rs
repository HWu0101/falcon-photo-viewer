//! Where the Library's roll stands, and that it holds that place until the person moves it (the owner, 15 and 17
//! November 2026: "After stepping on in the photo view, the roll stands at the photo you ended on"; "if it is already
//! showing a photo ... the app should always show the photo (or it's position), only case it starts from top is
//! opening a folder directly from the app's folder panel"; a folder dragged in while the Library is shown "stays in
//! the library view and starts from top"). Nothing is drawn here.
//!
//! - **The target** ([`Target`]): a roll has THE TOP or A PHOTO as its target, or none (`Free`). While it has one,
//!   `RollView::frame` asks [`Target::stand`] where the roll stands at every new snapshot (a folder arriving, a
//!   re-order when dates come in, another tile size, another window width) and when the target is set. The frame
//!   drops the target (`Free`) the moment the person moves the roll themselves: the scroller's place is another one
//!   than the frame left (a plain wheel step), or the scroll bar asked for a position. From then on the roll's own
//!   rule applies ("the first tile in view stays where it is"). Ctrl + wheel does not move the scroller, so it keeps
//!   the target.
//! - **Which target** ([`entered`]): the Library is entered while the photo view shows a photo: that photo, for a
//!   roll that starts new and for a parked roll shown again. No photo: the top for a new roll; a parked roll keeps
//!   what it has. While the Library is shown, clicking a parent carries the browsed photo
//!   (`RollView::opening_crumb`). Other new rolls (such as a folder dragged in) have the top.
//! - **"Stands at" a photo**: the uncovered part of the roll is below the title bar's lower edge (the roll's own
//!   upper edge in both looks) and above the bottom bar's top edge. A parked roll shown again whose photo's tile is
//!   wholly inside it does not move; otherwise, and for a new roll, the tile's row is centred there, kept inside the
//!   roll's ends. While the photo's folder has not arrived a new roll stays at its top and goes to the photo once,
//!   when it arrives.
//! - **Finding the photo** (when the target is set and at each new snapshot until found; never per frame): a Library
//!   list's photo by the opening engine's return point: its rank when its snapshot is the roll's shown one; else its
//!   key, once it is proved to name the same photo in the roll's snapshot (the same folder path and photo name); else
//!   the photo is found by that path and name (the roll was started anew: another walk numbers its folders anew). An
//!   ordinary list's photo by its name, in ONE pass over the rows of the roll's own folder once that folder's record
//!   is there. While the Library stands on a folder above the photo view's (a title bar folder menu's "Show in library
//!   view", `roll_open::show_above`), an ordinary list's photo by its own folder's path and its name, proved by its
//!   source files ([`Sources`]): the folder of that exact path (another spelling of it only once the walk is over,
//!   and only when one folder alone matches it), then the row of that name whose file is the shot's; once its folder
//!   has arrived; until then the roll is at its top. A row that is not proved is not stood at (as a photo not found).
//! - **A jump of the current photo while the Library is shown** ([`jumped`], [`take_jump`]): the Resume button, on the
//!   notice and in the notifications list, makes its photo current through the shared jump entry (`navigation.rs`,
//!   `sel_jump`), which tells the Library; a photo outside the installed list's stretch is made current by the far
//!   landing of Resume's window (`folder_opening.rs`, `OpenSession::far_landing`), which tells it the same way. At its
//!   next frame the roll takes that photo as its target, as at an entry over the roll it keeps, and stands at it once
//!   the photo's place is there (its folder arrived, the layout made): wholly uncovered, it does not move; otherwise
//!   its row, or its card in Months and Years, is centred as far as the scroll range allows. The outline goes to it.
//!   A jump while the photo view is shown is not recorded: the Library is told the photo when it is entered.
//! - **A file or a folder dragged in while the Library is shown** ([`dropped`], [`drop_resolved`]; `frame_control.rs`
//!   and `folder_opening.rs` call each in one place): a folder: the Library stays shown and that folder's roll has the top; a file (a photo
//!   or not: the folder's scan finds which): the photo view is shown through the Photo half of the title bar's switch, which does nothing
//!   in the full view, where the Library stays shown and the open goes on behind it; in the full view a photo (a file whose name the
//!   scan lists as a photo, `falcon_decode::photo_extension`) shows the photo view with it as a photo opened from Finder does, and the
//!   full view stays (the owner, 13 December 2026, question 12, answer B). A drop while the photo view is shown or nothing is open is
//!   not recorded here at all.
//! - **A photo opened from Finder while the Library is shown** ([`opened`]; macOS "Open With", a double click on an
//!   associated photo: `folder_opening.rs`, `mac_open_documents`; the owner, 7 December 2026: "A photo opened from
//!   Finder while the Library is shown loads behind the Library", answered "fix all 6"): remembered as a drop is, and a
//!   photo file shows the photo view with that photo, in the full view too (`show-photo-view`, the switch's Photo half
//!   without the title bar's refusal in the full view; the main session's decision, 7 December 2026: whether the window
//!   is in the full view does not change). A folder opened from Finder is as before: the Library stays shown and its
//!   roll is not sent to its top.
use crate::{
    head_service::PhotoKey,
    identity::ShotId,
    library_open::ReturnPoint,
    roll_model::{Node, Progress, RollSnapshot},
    roll_view::TOP_PAD,
    ui::MainWindow,
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The photo the photo view shows, as the roll is told it when the Library is entered.
pub(crate) enum Shown {
    /// The photo view's list is one the Library opened: the opening engine's return point for the photo (`None`:
    /// the engine has none).
    Library(Option<ReturnPoint>),
    /// An ordinary list: the photo's name. It lies in the roll's own folder.
    Named(String),
    /// An ordinary list while the Library stands on a folder above the photo view's (`roll_open::show_above`): the
    /// photo's own folder, its name and its source files. The folder is one inside the roll's.
    Within(PathBuf, String, Sources),
}

/// The file names a shown photo was listed with (`Shot::jpg`, `Shot::raw`): what proves that a row of the roll found by
/// the photo's name is that photo, and not another one the roll's listing gave the same name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sources {
    jpg: Option<std::ffi::OsString>,
    raw: Option<std::ffi::OsString>,
}

impl Sources {
    pub(crate) fn of(shot: &crate::Shot) -> Self {
        Self { jpg: leaf(&shot.jpg).map(ToOwned::to_owned), raw: leaf(&shot.raw).map(ToOwned::to_owned) }
    }

    /// Whether `row` (the record's shot) is the same photo: its finished picture is the same file, or its RAW is (a
    /// RAW + JPEG pair is one photo, so either of its files proves it).
    fn prove(&self, row: &crate::Shot) -> bool {
        self.jpg.is_some() && self.jpg.as_deref() == leaf(&row.jpg) || self.raw.is_some() && self.raw.as_deref() == leaf(&row.raw)
    }
}

/// A source file's own name.
fn leaf(path: &Option<PathBuf>) -> Option<&std::ffi::OsStr> {
    path.as_deref().and_then(Path::file_name)
}

/// The photo shown, from what the main loop has: whether the list is one the Library opened, the current photo's id
/// and the photo itself (both `None`: no photo, an empty folder).
pub(crate) fn shown(library_list: bool, id: Option<ShotId>, shot: Option<&crate::Shot>) -> Option<Shown> {
    if library_list {
        return Some(Shown::Library(id.and_then(crate::library_open::return_point)));
    }
    let shot = shot?;
    let folder = crate::roll_open::above_live().then(|| shot.jpg.as_deref().or(shot.raw.as_deref()).and_then(Path::parent)).flatten();
    Some(match folder {
        Some(folder) => Shown::Within(folder.to_owned(), shot.name.clone(), Sources::of(shot)),
        None => Shown::Named(shot.name.clone()),
    })
}

impl Shown {
    pub(crate) fn same_return_photo(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Library(Some(a)), Self::Library(Some(b))) => {
                Arc::ptr_eq(&a.snapshot, &b.snapshot) && a.photo == b.photo && a.rank == b.rank
            }
            (Self::Library(None), Self::Library(None)) => true,
            (Self::Named(a), Self::Named(b)) => a == b,
            (Self::Within(a, name_a, sources_a), Self::Within(b, name_b, sources_b)) => {
                a == b && name_a == name_b && sources_a == sources_b
            }
            _ => false,
        }
    }

    /// Resolve a cache-distance anchor in the parked roll without opening a file or moving its outline.
    pub(crate) fn parked_key(&self, snapshot: &Arc<RollSnapshot>) -> Option<PhotoKey> {
        match self {
            Self::Library(Some(point)) if Arc::ptr_eq(&point.snapshot, snapshot) => Some(point.photo),
            Self::Library(Some(point)) => find_again(point, snapshot).flatten(),
            Self::Named(name) => {
                let root = snapshot.folders.values().find(|node| node.parent.is_none())?;
                Some(PhotoKey { folder: root.ix, row: root.record.named_row(name)? })
            }
            Self::Within(folder, name, sources) => match photo_within(snapshot, folder, name, sources)? {
                Find::Key(photo) => Some(photo),
                _ => None,
            },
            Self::Library(None) => None,
        }
    }
}

/// What a roll holds until the person moves it.
pub(crate) enum Target {
    /// None: the person moved the roll (or the photo left it). The roll's own rule: the first tile in view stays.
    Free,
    Top,
    Photo(Stand),
}

pub(crate) struct Stand {
    find: Find,
    hold: Hold,
    /// The roll was kept (parked) when this target was set: it does not move while the photo's tile is wholly
    /// uncovered, and stays where it is while the photo is not found.
    parked: bool,
}

enum Find {
    Point(ReturnPoint),
    Name(Box<str>),
    /// A photo by its folder's path, its name and its source files (`Shown::Within`).
    Within(Box<Path>, Box<str>, Sources),
    Key(PhotoKey),
    /// The roll does not hold the photo (its own folder has no photo of that name, or a return point's photo is in
    /// none of its folders): not searched again.
    Missing,
}

enum Hold {
    /// The roll has not stood at the photo yet.
    First,
    /// The photo's row is centred in the uncovered part.
    Centre,
    /// The photo's tile is kept this far below the roll's upper edge (a parked roll that did not move).
    At(f64),
    /// A fresh walk of the same roll (`roll_again.rs`): the photo's tile stands this far below the roll's upper edge at
    /// every new snapshot once its folder has arrived, wholly in view or not; until then the roll stays where it is.
    Again { offset: f64, volume_refresh: bool },
}

/// The roll as the frame has it: its position, its view's height, its whole height, and the uncovered part of the
/// view (from, to; px below the view's upper edge).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    pub(crate) pos: f64,
    pub(crate) view: f64,
    pub(crate) total: f64,
    pub(crate) open: (f64, f64),
}

thread_local! {
    /// Passes over a folder's rows for a photo's name (a counting row: one for a target, none after it is found).
    #[cfg(test)]
    pub(crate) static SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Passes over a snapshot's folders, or over one folder's rows, for a return point's photo (`same_photo`'s step 4).
    #[cfg(test)]
    pub(crate) static POINT_SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// A path dropped on the window, or opened from Finder (`true`), while the Library was shown, until the app has
    /// resolved it (`drop_resolved`).
    static DROPPED: RefCell<Option<(PathBuf, bool)>> = const { RefCell::new(None) };
    /// A folder dropped while the Library was shown: the roll of this folder goes to its top (`take_top`).
    static TOP: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// The current photo was jumped to while the Library was shown (`jumped`), until the roll's frame takes it.
    static JUMPED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The target of a roll when the Library is entered (mounted). `parked`: the roll was kept while the photo view was
/// shown. `None`: the roll keeps the target it has.
pub(crate) fn entered(shown: Option<Shown>, parked: bool) -> Option<Target> {
    let find = match shown {
        Some(Shown::Library(Some(point))) => Find::Point(point),
        Some(Shown::Named(name)) => Find::Name(name.into()),
        Some(Shown::Within(folder, name, sources)) => Find::Within(folder.into(), name.into(), sources),
        _ if parked => return None,
        _ => return Some(Target::Top),
    };
    Some(Target::Photo(Stand { find, hold: Hold::First, parked }))
}

/// The target of a fresh walk of the same roll (`roll_again.rs`): the photo of `point` (the ended session's), `offset`
/// below the roll's upper edge, as it stood.
pub(crate) fn again(point: ReturnPoint, offset: f64, volume_refresh: bool) -> Target {
    Target::Photo(Stand { find: Find::Point(point), hold: Hold::Again { offset, volume_refresh }, parked: true })
}

/// The photo of `point` (the ended session's) in a fresh walk's `snapshot`: `Some(Some(key))` found, `Some(None)` not in
/// the roll, `None` while the walk may still bring its folder.
pub(crate) fn find_again(point: &ReturnPoint, snapshot: &RollSnapshot) -> Option<Option<PhotoKey>> {
    match same_photo(point, snapshot)? {
        Find::Key(photo) => Some(snapshot.order.ranks.contains_key(&photo).then_some(photo)),
        _ => Some(None),
    }
}

/// The photo's rank in `snapshot`. A name is searched once (then it is a key, or missing); a return point's snapshot
/// can only be the roll's at the first look (the roll's later snapshots are newer), so it is a key after that, or
/// missing; it stays a point only while the roll's walk may still bring its photo's folder (`same_photo`). A folder and
/// a name stay so, the same way, only until that folder has arrived (`photo_in`, `photo_within`).
fn rank(find: &mut Find, snapshot: &Arc<RollSnapshot>, failed_return: bool) -> Option<usize> {
    if let Find::Name(name) = find {
        let root = snapshot.folders.values().find(|n| n.parent.is_none())?;
        #[cfg(test)]
        SEARCHES.with(|n| n.set(n.get() + 1));
        *find = match (0..root.record.len()).find(|&row| root.record.name(row) == &**name) {
            Some(row) => Find::Key(PhotoKey { folder: root.ix, row: row as u32 }),
            None => Find::Missing,
        };
    }
    if let Find::Within(folder, name, sources) = find {
        *find = photo_within(snapshot, folder, name, sources)?;
    }
    match find {
        Find::Point(point) if Arc::ptr_eq(&point.snapshot, snapshot) => {
            let (rank, photo) = (point.rank, point.photo);
            *find = Find::Key(photo);
            Some(rank)
        }
        Find::Point(point) => {
            let found = same_photo(point, snapshot)?;
            // The listing can fail before the drive worker reports another departure.
            // Its missing row does not prove the photo was removed from the drive.
            if failed_return && matches!(found, Find::Missing) { return None; }
            *find = found;
            if let Find::Key(photo) = *find { snapshot.order.ranks.get(&photo).copied() } else { None }
        }
        Find::Key(photo) => snapshot.order.ranks.get(photo).copied(),
        Find::Name(_) | Find::Within(..) | Find::Missing => None,
    }
}

/// A return point's photo in `snapshot`, which is not the point's own: `Find::Key` (the roll's key of that photo),
/// `Find::Missing` (the roll does not hold it), or `None` while the roll's walk has not reached its folder YET (tried
/// again at the next snapshot). What the photo IS comes from the point's own snapshot: its folder's path and its name.
fn same_photo(point: &ReturnPoint, snapshot: &RollSnapshot) -> Option<Find> {
    let key = point.photo;
    let row = key.row as usize;
    fn name_in(node: &Node, row: usize) -> Option<&str> {
        (row < node.record.len()).then(|| node.record.name(row))
    }
    let Some((path, name)) = point.snapshot.folders.get(&key.folder).and_then(|n| Some((&n.path, name_in(n, row)?))) else {
        return Some(Find::Missing);
    };
    // Step 3, THE COMMON CASE (a newer snapshot of the same walk: the same folder numbers): the key is proved by two
    // lookups and two comparisons, so this path never scans.
    if snapshot.folders.get(&key.folder).is_some_and(|n| n.path == *path && name_in(n, row) == Some(name)) {
        return Some(Find::Key(key));
    }
    // Step 4, THE RARE CASE (the roll was ended and started anew: another walk, perhaps another top folder, numbers
    // its folders anew): the photo by its folder's path and its name.
    photo_in(snapshot, path, name)
}

/// The photo named `name` in the folder at `path` in `snapshot`: `Find::Key`, `Find::Missing` (the roll does not hold
/// it), or `None` while the roll's walk has not reached that folder YET (tried again at the next snapshot). One pass
/// over the snapshot's folders for the path, then one over that ONE folder's rows for the name. Acceptable here: it
/// runs only when a target is set and at a new snapshot until the photo is found (never per frame), and only after a
/// restart (`same_photo`; its step 3 keeps every ordinary entry free of it) or for the Library on a folder above the
/// photo view's (`photo_within`).
fn photo_in(snapshot: &RollSnapshot, path: &Path, name: &str) -> Option<Find> {
    #[cfg(test)]
    POINT_SEARCHES.with(|n| n.set(n.get() + 1));
    let Some(node) = snapshot.folders.values().find(|n| n.path.as_path() == path) else {
        // Folders arrive before the walk's end is told (one channel, in order): while it walks, the folder may come.
        return (snapshot.progress != Progress::Walking).then_some(Find::Missing);
    };
    Some(row_named(node, name).map_or(Find::Missing, |row| Find::Key(PhotoKey { folder: node.ix, row: row as u32 })))
}

/// The row named `name` in `node` (one pass over its rows). A folder arrives with its whole record, so a name not in
/// it now is not coming.
fn row_named(node: &Node, name: &str) -> Option<usize> {
    #[cfg(test)]
    POINT_SEARCHES.with(|n| n.set(n.get() + 1));
    (0..node.record.len()).find(|&row| node.record.name(row) == name)
}

/// The photo shown while the Library stands on a folder above the photo view's (`Shown::Within`), as [`photo_in`]
/// answers. ITS FOLDER: the snapshot's folder of exactly `folder`'s path. Another spelling of the same path
/// (`row_menu::same_folder`: letter case on Windows) is taken only once the walk is over (the exact one can no longer
/// come) and only when it is the one folder that matches so; two such folders (siblings whose names differ only by
/// case) leave the photo unproved. ITS ROW: the row named `name` whose source file is the shot's ([`Sources::prove`]);
/// a row that only shares the name (another listing named another file so) is not it. Unproved: `Find::Missing`, the
/// roll stays where it is (a new roll at its top).
fn photo_within(snapshot: &RollSnapshot, folder: &Path, name: &str, sources: &Sources) -> Option<Find> {
    #[cfg(test)]
    POINT_SEARCHES.with(|n| n.set(n.get() + 1));
    let node = match snapshot.folders.values().find(|n| n.path.as_path() == folder) {
        Some(node) => node,
        // Folders arrive before the walk's end is told (one channel, in order): while it walks, the exact one may come.
        None if snapshot.progress == Progress::Walking => return None,
        None => {
            let mut loose = snapshot.folders.values().filter(|n| crate::row_menu::same_folder(&n.path, folder));
            match (loose.next(), loose.next()) {
                (Some(node), None) => node,
                _ => return Some(Find::Missing),
            }
        }
    };
    let proved = row_named(node, name).filter(|&row| sources.prove(&node.record.shot(&node.path, row)));
    Some(proved.map_or(Find::Missing, |row| Find::Key(PhotoKey { folder: node.ix, row: row as u32 })))
}

impl Target {
    /// Predict the first position on returning to a known photo in a parked roll.
    pub(crate) fn parked_at(photo: PhotoKey) -> Self {
        Self::Photo(Stand { find: Find::Key(photo), hold: Hold::First, parked: true })
    }

    /// A second disconnect can interrupt a returning folder before this target can stand
    /// at its full offset. Carry its original offset and whichever identity it has reached.
    pub(super) fn into_again_place(self, shown: &Arc<RollSnapshot>) -> Option<(ReturnPoint, f64)> {
        let Self::Photo(Stand { find, hold: Hold::Again { offset, .. }, .. }) = self else { return None };
        let point = match find {
            Find::Point(point) => point,
            Find::Key(photo) => ReturnPoint { snapshot: shown.clone(), photo, rank: *shown.order.ranks.get(&photo)? },
            _ => return None,
        };
        Some((point, offset))
    }

    /// Keep the held photo at its window coordinate when the title bar moves the roll.
    pub(crate) fn shift_origin(&mut self, shown: &RollSnapshot, pos: f64, delta: f64) {
        match self {
            Self::Photo(stand) => {
                if let Find::Key(photo) = stand.find {
                    if let Some(tile) = shown.photo_rect(photo) {
                        stand.hold = Hold::At(tile.y + TOP_PAD - pos - delta);
                    }
                }
            }
            Self::Top if pos + delta > 0.0 => *self = Self::Free,
            _ => {}
        }
    }

    /// The photo a photo target names, in the roll's own keys: `Some(Some(key))` once it is known (its tile may still
    /// be missing while its folder has not arrived); `Some(None)` while a name has not been looked for yet, or a
    /// return point's photo is not known in this roll yet (the roll was started anew and its walk has not reached the
    /// photo's folder; in every other case `stand` has resolved the point when the target was set). `None`: the top,
    /// free, or a photo the roll does not hold. (`roll_keys`: the outline's photo; asked after `stand` in a frame.)
    pub(crate) fn photo(&self) -> Option<Option<PhotoKey>> {
        match self {
            Target::Photo(Stand { find: Find::Point(_) | Find::Name(_) | Find::Within(..), .. }) => Some(None),
            Target::Photo(Stand { find: Find::Key(photo), .. }) => Some(Some(*photo)),
            _ => None,
        }
    }
    /// Where the roll stands in `snapshot` for this target. `None`: the roll's own rule (the first tile in view
    /// stays where it is). Called when the target is set and at each new snapshot, never per frame.
    pub(crate) fn stand(&mut self, snapshot: &Arc<RollSnapshot>, at: Place) -> Option<f64> {
        let s = match self {
            Target::Free => return None,
            Target::Top => return Some(0.0),
            Target::Photo(s) => s,
        };
        let failed_return = matches!(s.hold, Hold::Again { volume_refresh: true, .. }) && snapshot.failed_folders > 0;
        let Some(tile) = rank(&mut s.find, snapshot, failed_return).and_then(|rank| snapshot.order.photos.get(rank)).and_then(|&photo| snapshot.photo_rect(photo)) else {
            match s.hold {
                // Not there (yet): a new roll shows what it has from its top; a parked one stays where it is.
                Hold::First => return (!s.parked).then_some(0.0),
                // A fresh walk whose photo's folder may still come: the roll stays where it is.
                Hold::Again { .. } if matches!(s.find, Find::Point(_)) => return None,
                _ => {}
            }
            *self = Target::Free; // the photo the roll stood at has left the roll
            return None;
        };
        let last = (at.total - at.view).max(0.0);
        if let Hold::Again { offset, .. } = s.hold {
            return Some((tile.y + TOP_PAD - offset).clamp(0.0, last));
        }
        // The tile's upper edge below the view's upper edge, for a position.
        let from_top = |pos: f64| tile.y + TOP_PAD - pos;
        let whole = |pos: f64| from_top(pos) >= at.open.0 && from_top(pos) + tile.h <= at.open.1;
        let centred = (tile.y + TOP_PAD + tile.h / 2.0 - (at.open.0 + at.open.1) / 2.0).clamp(0.0, last);
        let kept = match s.hold {
            Hold::First if s.parked => Some(at.pos),
            Hold::At(offset) => Some((tile.y + TOP_PAD - offset).clamp(0.0, last)),
            Hold::First | Hold::Centre | Hold::Again { .. } => None,
        };
        let pos = match kept.filter(|&pos| whole(pos)) {
            Some(pos) => {
                s.hold = Hold::At(from_top(pos));
                pos
            }
            None => {
                s.hold = Hold::Centre;
                centred
            }
        };
        Some(pos)
    }
}

/// `navigation.rs`, the shared jump entry (`sel_jump`), once the current photo is the one jumped to, and the far landing
/// of Resume's window (`folder_opening.rs`): while the Library is shown, its roll takes that photo as its target at its
/// next frame ([`take_jump`]) and stands at it once the photo's place is there, centred as far as the scroll range
/// allows unless it is wholly in view. While the photo view is shown: nothing.
pub(crate) fn jumped(app: &MainWindow) {
    if app.get_library_mounted() {
        JUMPED.with(|j| j.set(true));
    }
}

/// Whether the current photo was jumped to while the Library was shown. Asked once a frame while the Library is
/// shown; the answer is given once.
pub(crate) fn take_jump() -> bool {
    JUMPED.with(|j| j.replace(false))
}

/// `frame_control.rs`, the window's `DroppedFile`, before the open is begun: a path dropped while the Library is shown is
/// remembered until the app has resolved it. While the photo view is shown or nothing is open: nothing.
pub(crate) fn dropped(app: &slint::Weak<MainWindow>, path: &Path) {
    remember(app, path, false);
}

/// `folder_opening.rs`, `mac_open_documents`, before the open is begun: a path opened from Finder while the Library is
/// shown is remembered as a dropped one ([`dropped`]), and resolves as one for a photo file; a folder opened so is not
/// sent to its top ([`drop_resolved`]). While the photo view is shown or nothing is open: nothing.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn opened(app: &slint::Weak<MainWindow>, path: &Path) {
    remember(app, path, true);
}

fn remember(app: &slint::Weak<MainWindow>, path: &Path, from_finder: bool) {
    let shown = app.upgrade().is_some_and(|app| app.get_library_mounted());
    DROPPED.with(|d| *d.borrow_mut() = shown.then(|| (path.to_path_buf(), from_finder)));
}

/// `folder_opening.rs`, where the app takes a resolved open (`begin_resolved`): `path` is what was asked for, `dir` its folder,
/// `file` whether it named a file in `dir` (a photo or not: the folder's scan finds which). When it is the path dropped (or
/// opened from Finder) while the Library was shown, and the Library is still shown: a dropped file shows the photo view
/// through the Photo half of the title bar's switch (`toolbar-action`, which does nothing in the full view); a file opened
/// from Finder, and in the full view a dropped PHOTO (a file the folder's scan lists as a photo by its name,
/// `falcon_decode::photo_extension`), shows it through the switch's own function (`show-photo-view`), and the full view
/// stays (the owner, 13 December 2026, question 12, answer B: "For a photo, show the photo view with it and stay in full
/// screen"; a dropped file that is not a photo is as before: the full view's Library stays); a dropped folder leaves the
/// Library shown, and its roll has the top; a folder opened from Finder leaves the Library shown and nothing more. Any
/// other open: nothing.
pub(crate) fn drop_resolved(app: &slint::Weak<MainWindow>, path: &Path, dir: &Path, file: bool) {
    let Some((dropped, from_finder)) = DROPPED.with(|d| d.borrow_mut().take()) else { return };
    let Some(app) = app.upgrade().filter(|app| dropped == path && app.get_library_mounted()) else { return };
    let photo = || path.extension().and_then(|e| e.to_str()).is_some_and(falcon_decode::photo_extension);
    if file && (from_finder || (app.get_immersive() && photo())) {
        app.invoke_show_photo_view();
    } else if file {
        app.invoke_toolbar_action("photo-view".into(), 0.0, 0.0);
    } else if !from_finder {
        TOP.with(|t| *t.borrow_mut() = Some(dir.to_path_buf()));
    }
}

/// Whether a folder dropped while the Library was shown is `root`, the folder of the roll there is: that roll goes
/// to its top (the same folder dropped again; another folder's roll starts new, with the top). Asked once a frame
/// while the Library is shown; the answer is given once.
pub(crate) fn take_top(root: &Path) -> bool {
    TOP.with(|t| t.borrow_mut().take()).is_some_and(|dir| dir == root)
}

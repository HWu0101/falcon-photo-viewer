//! THE REVIEW PANEL OVER THE LIBRARY (stage 5, the interface part 2): the roll's side of the Review panel while the
//! Library is shown. The panel is one component, `ReviewPanel` (`review_panel.slint`), hosted as `selwrap` in
//! main_window.slint, with the photo view (fed by `review_selection::step_selection`) and the Library as its two
//! sources; nothing is drawn here. This module is the Library's PRODUCER of
//! what that panel reads (the window's `lib-*` properties) and the Library's side of what a person does on it. The
//! panel's rows are written by the ONE writer both producers share (`review_rows.rs`).
//!
//! - **The list** ([`Review::ranks`]): the photos of the open tab, as their ranks in the shown snapshot, in the
//!   roll's own order. Reviewed, Picks, Rejects, Rated and Rotated are the Library's review list
//!   (`shown.review_list`: every shown folder's marks and pending turns, indexed by the order worker); their counts
//!   and the six star numbers' are that list's own (`len`, no walk). The Selected tab (5) is the roll's choice
//!   (`Choice::ranks`: one hash lookup a chosen photo and a sort, kept until the choice or the order changes). A star
//!   number narrows any tab, as the reference ANDs it. A photo that loses its last mark leaves its tab at the next
//!   frame, as the reference's tile does.
//! - **The line between folders** (`review_rows::Lay`, [`starts`]): in the Folder view a new heading of the roll
//!   starts a new row of the panel, and a rule stands between the two folders' rows (the owner, 17 November 2026:
//!   "draw a divider line between folders in folders view, and just one big list in timeline"). The rows are
//!   therefore of unequal pitch there; this producer says where a new row starts and the writer's `Lay` places
//!   every row.
//! - **The rows are a window** (`review_rows::Rows::write`): a tab can hold tens of thousands of photos, so only
//!   the rows near the panel's view (two rows of margin above and below) are in the model; the list's whole height
//!   is the scroller's extent (`lib-sel-content-h`) and two spacers keep the real rows in their place. Scrolling
//!   moves the window by removing and adding rows at its ends, so a row that stays keeps its tiles (their hover, a
//!   press held on them). A row is written again only when a tile's inputs changed ([`Sig`]). The photo view's
//!   panel is written the same way, by the same code.
//! - **A tile is a bound row** ([`Review::bound`], `ReviewRow`): the window's photos are bound to the listing they
//!   were read from; a tile's stars, flag, reject, pending turn and folder name are its row's, and a click, a double
//!   click, a mark and the tile's menu go through that row, which finds its photo again by folder and name in the
//!   listing shown at that moment, or does nothing. The held rows are let go when the panel closes and when the roll
//!   ends (a held row keeps its walk's worker alive).
//! - **A tile's picture** ([`Review::pics`]): asked of the roll's picture service for the window's bound rows
//!   (`Picture::panel_thumbs`: the session's kept pixels when they cover the tile, else one read through the same
//!   drive scheduler and cloud rule), nearest the middle of the panel's view first, at the tile's real device size.
//!   Until a picture is there the tile shows the reference's well, its cloud mark for a file only in the cloud, its
//!   broken-picture mark for a failed read. A tile keeps its picture while its row is written again for another
//!   reason (a mark, the selection) and while a newer one is prepared (another colour output). The service is asked
//!   when the window's photos changed and at each frame while a picture is still awaited (its answers arrive inside
//!   the call; it asks nothing of the drive before the Library's thumbnail worker has started). An empty request
//!   withdraws the panel's reads when it closes; leaving the Library ends the service itself. The jump list's entries
//!   have a request set of their own at their own size (`Picture::panel_jump_thumbs`, below), which never moves the
//!   window's.
//! - **The jump list** ([`Jump`], [`jump_rows`]): the photo view's jump list (`PhotoJump`, the owner's design of 29
//!   October 2026), over the Library's list: its entries are rows of the panel's list sampled for the panel's tier by
//!   the same rule (`support::jump_rows`, kept by `support::jump_rows_kept`), published as `lib-jump-rows`, each entry's
//!   tiles made from its photos bound as the window's are (`snapshot.review_window` for a tab, `review_row` for the
//!   Selected tab; let go when the panel closes and when the roll ends). In the Folder view a folder starts a new row,
//!   so the rows are of unequal pitch: for each entry the folder lines and the one-photo rows above it and the lines
//!   above its stretch (`review_rows::Lay::jump_places`) go to the panel, which adds them to its equal-pitch places, so
//!   a press puts the row where it really stands, the current entry follows the real places and the label names the
//!   row's real places in the list. A press scrolls the panel, never the roll. Each view keeps its own list: the host
//!   writes the open list into the shown view's property (`lib-jump-open` here), so the photo view's producer, which
//!   keeps running behind the Library, asks nothing for its entries meanwhile. The entries' pictures are the picture
//!   service's jump set (`Picture::panel_jump_thumbs`: the window's reads go first), at an entry's largest drawn size
//!   (its full zoom, from the tier's pitch `lib-jump-pitch`, in device pixels), asked only while the list is open, from
//!   the entry under the pointer (else the current entry, `lib-jump-focus`) outward (the owner, testing rc.2:
//!   "Thumbnails near the pointer first"); when it closes the queued reads are withdrawn and the pictures there stay
//!   while the panel is open ("Keep list thumbnails between opens"); an empty request when the panel closes and in
//!   immersive; leaving the Library ends the service. Until a picture is there an entry shows the well, or the cloud
//!   mark for a photo only in the cloud (the service's cloud gate: never read).
//! - **The large preview under a resting pointer** ([`Preview`]): the reference's card (`HoverPreview`, the window's
//!   `sel-preview-*`), with the reference's own timing (`support::hover_preview_step`: a third of a second's rest, an
//!   instant swap between tiles, a short linger, hidden by a press or Escape until the pointer moves on), room rule and
//!   card size (`support::hover_card`). Its picture is the roll's (`Picture::panel_hover`, asked at every frame while
//!   the card is wanted: its answers arrive inside the call): the tile's own picture stands in until the larger one
//!   is there, with the reference's "Loading" word. Behind the switch `review-lib-hover-preview` (on).
//! - **When it runs** ([`RollView::review_frame`], from the roll's frame): with the panel closed it is one compare of
//!   a number (the counts' publication) and a flag read. Open, it reads the window's dozen photos; the list is made
//!   again only when the listing, the review list, the choice, the tab or the star number changed.
//! - **The pin** ([`RollView::review_key`]): the panel's pin over the Library, called by the roll's keys first.
use super::*;
use crate::{
    head_service::PhotoKey,
    review_rows::{Kept, Rows, Source, SEL_TILE_H},
    roll_model::{CountState, Cut, ReviewFilter, ReviewRow},
    ui::{FilmItem, SelTileRow},
};
pub(crate) use crate::review_rows::Lay;
use slint::Model;

/// What the list was made from: the tab, the star number, the choice's revision (the Selected tab only), the review
/// list's publication, the listing's content, the roll's session and the room round a folder line.
type ListKey = (i32, i32, u64, u64, usize, usize, u32);

/// The tab's filter of the Library's review list (`None`: the Selected tab, which is the roll's choice).
fn filter_of(tab: i32) -> Option<ReviewFilter> {
    match tab {
        1 => Some(ReviewFilter::Picks),
        2 => Some(ReviewFilter::Rejects),
        3 => Some(ReviewFilter::Rated),
        4 => Some(ReviewFilter::Rotated),
        5 => None,
        _ => Some(ReviewFilter::Reviewed),
    }
}

/// One tile's inputs that can change while the list is the same.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Sig {
    rank: usize,
    idx: usize,
    bits: u8,
    turns: u8,
    chosen: bool,
    cloud: bool,
    current: bool,
    /// The row this tile starts has a folder line above it.
    line: bool,
    /// The tile's picture: which one it shows (0: none) and what the service last said.
    pic: u32,
    state: PicState,
}

/// What the picture service last answered for a tile.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum PicState {
    /// Not there yet (asked again at the next frame).
    #[default]
    Awaited,
    Ready,
    /// The file is only in the cloud: nothing is read (the cloud rule).
    Cloud,
    Failed,
}

/// One tile's picture as the panel holds it: the photo it is of (its rank in the listed order and the pending turn
/// the picture was made for), the picture (`id` 0: none yet) and the service's last answer.
#[derive(Clone, Default)]
struct Pic {
    rank: usize,
    turns: u8,
    id: u32,
    image: slint::Image,
    state: PicState,
}

/// The large preview between frames: the reference's hover state, the clock it runs on, an Escape waiting for the next
/// frame, whether the roll's service holds a request, and the card as last given to the window.
#[derive(Default)]
struct Preview {
    state: crate::support::HoverState,
    epoch: Option<std::time::Instant>,
    escape: bool,
    asked: bool,
    card: Option<(slint::Image, bool, (f32, f32))>,
}

impl Preview {
    /// The card as the window has it (`None`: no card).
    fn show(&mut self, app: &MainWindow, card: Option<(slint::Image, bool, (f32, f32))>) {
        if self.card == card {
            return;
        }
        match &card {
            Some((image, loading, (w, h))) => {
                app.set_sel_preview_img(image.clone());
                app.set_sel_preview_w(*w);
                app.set_sel_preview_h(*h);
                app.set_sel_preview_loading(*loading);
                app.set_sel_preview_shown(true);
            }
            None => {
                app.set_sel_preview_img(slint::Image::default());
                app.set_sel_preview_loading(false);
                app.set_sel_preview_shown(false);
            }
        }
        self.card = card;
    }
}

/// THE JUMP LIST OVER THE LIBRARY between frames (see the module's entry "The jump list").
#[derive(Default)]
struct Jump {
    /// The sampled rows, the row count they were sampled for, the tier, and what they were sampled on (the tab, the
    /// star number, the listing's order, the roll's session): a new tier or another of those samples afresh.
    picks: Vec<usize>,
    basis: usize,
    n: usize,
    ident: Option<(i32, i32, usize, usize)>,
    /// The entries' photos, bound to the listing they were read from (each entry's one or two, with its list place and
    /// its entry, in the entries' order), and the rows they were bound for.
    bound: Vec<(usize, usize, ReviewRow)>,
    rows: Vec<usize>,
    /// Each bound photo's picture; what the picture service's jump set was last asked with (the entry's device size at
    /// its full zoom, the colour output); whether the list was open at the last frame; the photos were bound again since
    /// the last frame; how many times a picture changed (the entries' tiles are compared again then).
    pics: Vec<Pic>,
    asked: Option<([u32; 2], (falcon_color::Gamut, u64))>,
    /// The photos (ranks, sorted) the jump set was last asked for: a closed list calls it again only when the photos it
    /// has answered are other ones (a new listing rebinds the same photos at each publication).
    held: Vec<usize>,
    was_open: bool,
    rebound: bool,
    epoch: u64,
    /// Each entry's tiles' inputs as the model holds them, and what they were last compared on (the list, the outlined
    /// photo's place, the choice's revision, the pictures' changes).
    sigs: Vec<[Option<Sig>; 2]>,
    compared: Option<(ListKey, Option<usize>, u64, u64)>,
    model: Option<Rc<slint::VecModel<SelTileRow>>>,
    /// How many times the jump set was asked for pictures and told the panel wants none, and the photos (their ranks)
    /// and the size of the last question (the rows that count; kept through a release).
    #[cfg(test)]
    asks: usize,
    #[cfg(test)]
    withdrawn: usize,
    #[cfg(test)]
    order: Vec<usize>,
    #[cfg(test)]
    px: Option<[u32; 2]>,
}

impl Jump {
    /// The entries' model, made and handed to the window once.
    fn model(&mut self, app: &MainWindow) -> Rc<slint::VecModel<SelTileRow>> {
        self.model.get_or_insert_with(|| {
            let model = Rc::new(slint::VecModel::default());
            app.set_lib_jump_tiles(slint::ModelRc::from(model.clone()));
            model
        }).clone()
    }
    /// Lets go of the sampled rows, the photos bound for their tiles and the tiles (the panel closed, the Library's full
    /// view, the roll ended).
    fn release(&mut self, app: &MainWindow) {
        if self.picks.is_empty() && self.bound.is_empty() && self.sigs.is_empty() {
            return;
        }
        let model = self.model.take();
        #[cfg(test)]
        let counts = (self.asks, self.withdrawn, std::mem::take(&mut self.order), self.px);
        *self = Self { model, ..Default::default() };
        #[cfg(test)]
        { (self.asks, self.withdrawn, self.order, self.px) = counts; }
        if let Some(model) = &self.model {
            if model.row_count() > 0 { model.set_vec(Vec::new()); }
        }
        app.set_lib_jump_rows(Default::default());
        app.set_lib_jump_lines(Default::default());
        app.set_lib_jump_singles(Default::default());
        app.set_lib_jump_from_lines(Default::default());
    }
}

/// The Library's Review panel, as the roll keeps it between frames.
#[derive(Default)]
pub(super) struct Review {
    key: Option<ListKey>,
    /// The order the list's ranks are of (the listing's own, kept: a publication that changes only counts or marks
    /// shares it; a new order writes every real row again), and the roll's session it was read in.
    listed: Option<Arc<Vec<PhotoKey>>>,
    session: usize,
    /// The listed photos' ranks in `listed`, ascending.
    ranks: Vec<usize>,
    /// How many times the list was made (one more each time `ranks` is made again): what the Library's export facts
    /// (`library_export.rs`) are counted from is this list, so they are counted again only when it is made again.
    relists: u64,
    lay: Lay,
    /// The roll's choice as ranks (the choice's revision it was read at): the Selected tab's photos before the star
    /// number narrows them. Kept, so a mark under the Selected tab does not sort the choice again.
    picked: Option<(u64, Vec<usize>)>,
    /// The window of real rows as it stands in the model, with each real tile's inputs (the one writer's memory).
    rows: Rows<Sig>,
    /// The window's photos, bound to the listing they were read from: the rows of the list places from `bound_at` on.
    bound: Vec<ReviewRow>,
    bound_at: usize,
    /// The window's pictures, one a bound row; the last picture's id; and what the service was last asked with (the
    /// tile's device size, the colour output).
    pics: Vec<Pic>,
    pic_id: u32,
    preview: Preview,
    asked: Option<([u32; 2], (falcon_color::Gamut, u64))>,
    model: Option<Rc<slint::VecModel<SelTileRow>>>,
    /// Where the window's folder lines stand, as last given to the window.
    lines: Vec<f32>,
    /// What the window's properties were last given (the counts' publication; the choice's revision and the roll's
    /// photos), so an unchanged frame writes nothing.
    counts: Option<u64>,
    chosen: Option<(u64, usize)>,
    /// The tab a person was on before Selected: where the panel returns when the selection empties (the reference's
    /// `sel_exit_mode`).
    before_selected: i32,
    /// A list place whose tile the panel brings into view at the next frame (a pinned step).
    reveal: Option<usize>,
    /// The close reminder's "Open Review" asked for the listed photo nearest the outlined one, in the roll's order, in
    /// the middle of the view at the next frame (the owner, 24 November 2026; [`RollView::review_toward_outline`]).
    toward: bool,
    jump: Jump,
    /// How many times the list's photos were gathered (a tab's rows fetched, the choice sorted: the rows that count;
    /// the rows written again are counted by the writer, [`Review::writes`]).
    #[cfg(test)]
    pub(super) builds: usize,
    /// How many times the picture service was asked for tiles, and how many times it was told the panel wants none.
    #[cfg(test)]
    pub(super) asks: usize,
    #[cfg(test)]
    pub(super) withdrawn: usize,
}

impl Review {
    /// How many rows that stayed in the window were written again, in all (the rows that count).
    #[cfg(test)]
    pub(super) fn writes(&self) -> usize {
        self.rows.writes
    }
    /// How many bound rows the panel holds (the rows that count).
    #[cfg(test)]
    pub(super) fn held(&self) -> usize {
        self.bound.len()
    }
    /// The tile size the picture service was last asked with, in device pixels (the rows that count).
    #[cfg(test)]
    pub(super) fn asked_px(&self) -> Option<[u32; 2]> {
        self.asked.map(|asked| asked.0)
    }
    /// The jump list's pictures (the rows that count): how many times the jump set was asked and told the panel wants
    /// none, the photos (ranks) of the last question in its order, and its size in device pixels.
    #[cfg(test)]
    pub(super) fn jump_asks(&self) -> (usize, usize) {
        (self.jump.asks, self.jump.withdrawn)
    }
    #[cfg(test)]
    pub(super) fn jump_order(&self) -> (&[usize], Option<[u32; 2]>) {
        (&self.jump.order, self.jump.px)
    }
    /// The model, made and handed to the window once.
    fn model(&mut self, app: &MainWindow) -> Rc<slint::VecModel<SelTileRow>> {
        self.model.get_or_insert_with(|| {
            let model = Rc::new(slint::VecModel::default());
            app.set_lib_sel_rows(slint::ModelRc::from(model.clone()));
            model
        }).clone()
    }
    /// Lets go of the list, its rows and the photos bound for them (the panel closed, the Library's full view, the
    /// roll ended).
    fn release(&mut self, app: &MainWindow) {
        self.reveal = None;
        self.toward = false;
        self.jump.release(app);
        if self.key.take().is_none() && self.rows.window().1 == 0 && self.bound.is_empty() {
            return;
        }
        self.listed = None;
        self.picked = None;
        self.ranks = Vec::new();
        self.lay = Lay::default();
        self.bound = Vec::new();
        self.bound_at = 0;
        self.pics = Vec::new();
        self.asked = None;
        match &self.model {
            Some(model) => self.rows.release(model),
            None => self.rows.forget(),
        }
        self.set_lines(app, Vec::new());
        Source::Library.publish_list(app, &self.lay);
        Source::Library.publish_window(app, &Default::default());
        app.set_lib_cur_idx(-1);
    }
    fn set_lines(&mut self, app: &MainWindow, lines: Vec<f32>) {
        if self.lines != lines {
            app.set_lib_sel_lines(slint::ModelRc::new(slint::VecModel::from(lines.clone())));
            self.lines = lines;
        }
    }
}

/// One tile's inputs: the photo at the list place `idx` as its bound row has it, and the picture the panel holds for it
/// (`line`: the row this tile starts has a folder line above it; `current`: the outlined photo's place).
fn tile_sig(snapshot: &RollSnapshot, choice: &choice::Choice, current: Option<usize>, idx: usize, line: bool, row: &ReviewRow, pic: Option<&Pic>) -> Sig {
    let photo = snapshot.order.photos[row.rank];
    let record = &snapshot.folders[&photo.folder].record;
    let state = pic.map_or(PicState::Awaited, |pic| pic.state);
    Sig { rank: row.rank, idx, bits: row.marks, turns: row.turns, chosen: choice.contains(snapshot, photo),
        cloud: state == PicState::Cloud || record.file_cloud(photo.row as usize).0, current: Some(idx) == current, line,
        pic: pic.map_or(0, |pic| pic.id), state }
}

/// What a tile shows: the reference's tile (`make_film_item`) for the photo of `sig`, its bound row and its picture.
fn tile_item(snapshot: &RollSnapshot, current: Option<usize>, row: &ReviewRow, pic: Option<&Pic>, sig: &Sig) -> FilmItem {
    let photo = snapshot.order.photos[sig.rank];
    let node = &snapshot.folders[&photo.folder];
    let shot = node.record.shot(&node.path, photo.row as usize);
    let review = marks::review_of(sig.bits);
    // The tile's picture when the panel holds one; until then the reference's well, its cloud mark (a file only in the
    // cloud) or its broken-picture mark (a failed read): `make_film_item` gives a picture the last word.
    let picture = pic.filter(|pic| pic.id != 0).map(|pic| pic.image.clone());
    let mut item = crate::folder_grid::make_film_item(&shot, sig.idx, current.unwrap_or(usize::MAX), picture.clone().unwrap_or_default(), picture.is_some(),
        review.rating, review.mark, sig.turns, &node.number_plan, sig.state == PicState::Failed, sig.chosen, sig.cloud);
    // LB3 (the owner, 14 November 2026): the folder after every number, the photo's own folder's name.
    item.folder = row.folder_name().as_ref().into();
    // The row under a folder line stands lower by the line's room (`gridcol` reads it off the row's first tile).
    item.divider_before = sig.line;
    item
}

/// The list places that start a new row: in the Folder view the first listed photo of each heading of the roll
/// (`order.slices`, each a run of ranks), found by two searches a heading; elsewhere the list's first place alone.
fn starts(ranks: &[usize], snapshot: &RollSnapshot) -> Vec<usize> {
    if ranks.is_empty() {
        return Vec::new();
    }
    if snapshot.cut != Cut::Folder {
        return vec![0];
    }
    let mut starts: Vec<usize> = snapshot.order.slices.iter().filter_map(|slice| {
        let at = ranks.partition_point(|&r| r < slice.ranks.start);
        (at < ranks.len() && ranks[at] < slice.ranks.end).then_some(at)
    }).collect();
    starts.sort_unstable();
    starts.dedup();
    if starts.first() != Some(&0) { starts.insert(0, 0); }
    starts
}

/// THE JUMP LIST'S ROWS over the Library, as the photo view's (`review_selection::step_selection`): `n` rows sampled
/// evenly for the panel's tier (`lib-jump-n`), kept while the row count moves by less than one entry's spacing from the
/// count they were sampled for (the owner, testing rc.2: "Re-sample after bigger changes"; `support::jump_rows_kept`),
/// sampled afresh for a new tier, tab, star number, listing or session (`ident`). Published when they change. Whether
/// the rows are other rows than before.
fn jump_rows(app: &MainWindow, jump: &mut Jump, rows: usize, ident: (i32, i32, usize, usize)) -> bool {
    let n = app.get_lib_jump_n().max(0) as usize;
    let kept = if jump.n == n && jump.ident == Some(ident) { crate::support::jump_rows_kept(&jump.picks, jump.basis, rows, n) } else { None };
    let (picks, basis) = match kept {
        Some(picks) => (picks, jump.basis),
        None => (crate::support::jump_rows(rows, n), rows),
    };
    let changed = picks != jump.picks || basis != jump.basis;
    (jump.picks, jump.basis, jump.n, jump.ident) = (picks, basis, n, Some(ident));
    if app.get_lib_jump_basis() != basis as i32 { app.set_lib_jump_basis(basis as i32); }
    let shown = app.get_lib_jump_rows();
    if shown.row_count() != jump.picks.len() || jump.picks.iter().enumerate().any(|(i, &r)| shown.row_data(i) != Some(r as i32)) {
        app.set_lib_jump_rows(slint::ModelRc::new(slint::VecModel::from(jump.picks.iter().map(|&r| r as i32).collect::<Vec<i32>>())));
    }
    changed
}

impl RollView {
    /// The tile at `idx` of the panel's list: the listing shown now and the tile's bound row (`None`: no such tile
    /// in the window, or the panel is not showing the Library's list). What a person does on the tile goes through
    /// the row, which finds its photo in the shown listing by folder and name, or not at all.
    pub(crate) fn review_bound(&self, idx: i32) -> Option<(Arc<RollSnapshot>, ReviewRow)> {
        let shown = self.session.as_ref()?.shown.clone()?;
        self.review.key?;
        let at = usize::try_from(idx).ok()?.checked_sub(self.review.bound_at)?;
        Some((shown, self.review.bound.get(at)?.clone()))
    }
    /// The panel's list as ranks of the shown snapshot (`None`: the panel is not showing the Library's list, or its
    /// list is of another listing than the one shown now).
    pub(crate) fn review_list(&self) -> Option<&[usize]> {
        let shown = self.session.as_ref()?.shown.as_ref()?;
        self.review.key?;
        self.review.listed.as_ref().is_some_and(|o| Arc::ptr_eq(o, &shown.order.photos)).then_some(self.review.ranks.as_slice())
    }
    /// The panel's list with the snapshot its ranks are of and the number of the list's making (`Review::relists`), for
    /// the Library's export (`library_export.rs`: the Export button's count, the sheet's words, the run's set).
    pub(crate) fn review_set(&self) -> Option<(&Arc<RollSnapshot>, &[usize], u64)> {
        let ranks = self.review_list()?;
        Some((self.session.as_ref()?.shown.as_ref()?, ranks, self.review.relists))
    }
    /// What the panel's list was made over: the roll's session (`RollView::session_identity`), the tab and the star
    /// number (`None` as [`RollView::review_list`]). The Library's export counts a run only over a list made over what
    /// its press was made over (`library_export.rs`).
    pub(crate) fn review_over(&self) -> Option<(usize, i32, i32)> {
        self.review_list()?;
        let (tab, star, _, _, _, session, _) = self.review.key?;
        Some((session, tab, star))
    }
    /// The star number the panel's list is narrowed by (-1: none).
    pub(crate) fn review_star(app: &MainWindow) -> i32 {
        app.get_sel_rating_filter().clamp(-1, 5)
    }
    /// The roll ended: the Library's panel has nothing to show, the photos bound for its tiles are let go (a held row
    /// keeps its walk's worker alive) and the title bar's two numbers go.
    pub(super) fn review_end(&mut self, app: &MainWindow) {
        self.review_parked(app);
        self.review.release(app);
        app.set_lib_sel_opening(true);
        self.review.counts = None;
        self.review.chosen = None;
        app.set_lib_count_picks(0);
        app.set_lib_count_rejects(0);
        app.set_lib_count_reviewed(0);
        app.set_lib_count_rated(0);
        app.set_lib_count_rotated(0);
        app.set_lib_count_all(0);
        app.set_lib_count_selected(0);
        app.set_lib_selected_chip_label(Default::default());
    }
    /// Once a roll frame that has a shown snapshot (the Library is mounted). See the module's "When it runs".
    pub(super) fn review_frame(&mut self, app: &MainWindow) {
        let cancelled = self.cancelled;
        let Some(s) = self.session.as_mut() else { return };
        let Some(snapshot) = s.shown.clone() else { return };
        let review = &mut self.review;
        // The whole Library's picks and rejects (the panel's chips and the title bar's), with each publication.
        let published = snapshot.review_counts.source_revision;
        if review.counts != Some(published) {
            review.counts = Some(published);
            app.set_lib_count_picks(snapshot.review_counts.picks as i32);
            app.set_lib_count_rejects(snapshot.review_counts.rejects as i32);
        }
        let photos = snapshot.order.photos.len();
        if review.chosen != Some((s.choice.revision(), photos)) {
            s.choice.sync(&snapshot);
            review.chosen = Some((s.choice.revision(), photos));
            let n = s.choice.len();
            app.set_lib_count_all(photos as i32);
            app.set_lib_count_selected(n as i32);
            app.set_lib_selected_chip_label(crate::support::selected_chip_label(n).into());
        }
        if !app.get_sel_open() || app.get_immersive() {
            // The panel wants no picture any more: its reads still queued are withdrawn, the window's and the jump list's.
            if review.asked.is_some() {
                if let (Some(picture), Some(gear)) = (s.picture.as_mut(), self.gear.as_ref()) {
                    picture.panel_thumbs(&snapshot, &[], [0, 0], (gear.colour)());
                    #[cfg(test)]
                    { review.withdrawn += 1; }
                }
            }
            if review.jump.asked.is_some() {
                if let (Some(picture), Some(gear)) = (s.picture.as_mut(), self.gear.as_ref()) {
                    picture.panel_jump_thumbs(&snapshot, &[], [0, 0], (gear.colour)());
                    #[cfg(test)]
                    { review.jump.withdrawn += 1; }
                }
            }
            // …and no large preview.
            if review.preview.asked {
                if let (Some(picture), Some(gear)) = (s.picture.as_mut(), self.gear.as_ref()) {
                    picture.panel_hover(&self.panel_open, &snapshot, None, [1, 1], (gear.colour)());
                }
            }
            review.preview = Preview { card: review.preview.card.take(), ..Default::default() };
            review.preview.show(app, None);
            review.release(app);
            // The panel's list is gone: the height its mirror keeps is an earlier opening's (`sel-vp-live`, below).
            if app.get_sel_vp_live() {
                app.set_sel_vp_live(false);
            }
            return;
        }
        // The tab. Selected with nothing chosen leaves for the tab a person came from, as the reference's exit.
        let tab = app.get_filter_mode();
        if tab != 5 {
            review.before_selected = tab;
        } else if s.choice.is_empty() && !s.choice_pending() {
            // (A fresh walk's choice is still to come back, `roll_again.rs`: the Selected tab stays.)
            if let Some(to) = crate::support::sel_exit_mode(tab, review.before_selected) {
                app.invoke_set_filter(to);
            }
        }
        let tab = app.get_filter_mode();
        let star = Self::review_star(app);
        let digit = (star >= 0).then_some(star as u8);
        let filter = filter_of(tab);
        // ONE place for the folder line's room (the window's `review-lib-line-room`: 12 px above and below).
        let room = app.get_review_lib_line_room().max(0.0);
        s.choice.sync(&snapshot);
        let key: ListKey = (tab, star, if filter.is_none() { s.choice.revision() } else { 0 }, published,
            Arc::as_ptr(&snapshot.content) as usize, cancelled, room.to_bits());
        let relisted = review.key != Some(key);
        if relisted {
            review.key = Some(key);
            review.relists += 1;
            if review.session != cancelled || !review.listed.as_ref().is_some_and(|o| Arc::ptr_eq(o, &snapshot.order.photos)) {
                review.listed = Some(snapshot.order.photos.clone());
                review.session = cancelled;
                review.picked = None;
                review.rows.forget(); // names and numbers may be another listing's: every real row is written again
                review.pics.clear(); // and a rank is another photo
                // The rows are set whole, and a tile that goes away under the pointer never says its hover ended.
                if app.get_lib_sel_hover_idx() != -1 { app.set_lib_sel_hover_idx(-1); }
            }
            // The star numbers' counts are over the tab (the reference's histogram: the star number itself is not in
            // its predicate).
            let mut stars = [0i32; 6];
            let list = &snapshot.review_list;
            review.ranks = match filter {
                Some(filter) => {
                    for (d, n) in stars.iter_mut().enumerate() { *n = list.len(filter, Some(d as u8)) as i32; }
                    #[cfg(test)]
                    { review.builds += 1; }
                    snapshot.review_window(filter, digit, 0..list.len(filter, digit)).iter().map(|row| row.rank).collect()
                }
                None => {
                    let revision = s.choice.revision();
                    if review.picked.as_ref().map(|p| p.0) != Some(revision) {
                        review.picked = Some((revision, s.choice.ranks(&snapshot)));
                        #[cfg(test)]
                        { review.builds += 1; }
                    }
                    let picked = &review.picked.as_ref().expect("just read").1;
                    let mut ranks = Vec::with_capacity(if digit.is_some() { 0 } else { picked.len() });
                    for &rank in picked {
                        let rating = list.value(rank) & 7;
                        stars[usize::from(rating).min(5)] += 1;
                        if digit.is_none_or(|d| d == rating) { ranks.push(rank); }
                    }
                    ranks
                }
            };
            review.lay = Lay::new(review.ranks.len(), &starts(&review.ranks, &snapshot), room);
            app.set_lib_count_reviewed(list.len(ReviewFilter::Reviewed, None) as i32);
            app.set_lib_count_rated(list.len(ReviewFilter::Rated, None) as i32);
            app.set_lib_count_rotated(list.len(ReviewFilter::Rotated, None) as i32);
            let zero = list.len(ReviewFilter::Reviewed, Some(0)) as i32;
            if app.get_lib_dchip_landing_zero() != zero { app.set_lib_dchip_landing_zero(zero); }
            let shown = app.get_lib_dchip_counts();
            if shown.row_count() != 6 || (0..6).any(|d| shown.row_data(d) != Some(stars[d])) {
                app.set_lib_dchip_counts(slint::ModelRc::new(slint::VecModel::from(stars.to_vec())));
            }
            let rows = review.lay.rows() as i32;
            // A list that lost rows: a tile that goes away under the pointer never says its hover ended.
            if rows < app.get_lib_sel_row_count() && app.get_lib_sel_hover_idx() != -1 { app.set_lib_sel_hover_idx(-1); }
            Source::Library.publish_list(app, &review.lay);
            let extra = review.lay.extra();
            if app.get_lib_sel_line_extra() != extra { app.set_lib_sel_line_extra(extra); }
        }
        let current = s.current.rank(&snapshot).and_then(|rank| review.ranks.binary_search(&rank).ok());
        let cur = current.map_or(-1, |i| i as i32);
        if app.get_lib_cur_idx() != cur { app.set_lib_cur_idx(cur); }
        // The scroller: inside the list's range; the opening scroll (the reference's: the outlined photo's row in
        // the middle, once the panel's height is known); a pinned step's tile brought into view.
        //
        // ALL OF IT WAITS FOR THE LIST THAT EXISTS NOW (Codex review 123, the same cause as the photo view's). The
        // panel's list is made anew at each opening, at its top, and as it is made it takes every scroll request made
        // before it without moving (`scroller-made`); its mirror's height outlives it. A tick between the opening and
        // the list's making took a height kept from an earlier opening as a made list, asked for the place, and the
        // list stayed at its top. So nothing is asked until the list made since the panel was last closed has
        // reported (`sel-vp-live`: one scroller serves both views; the list's making sets it, a tick that sees the
        // panel closed clears it), and until then the rows are the top's, where the new list starts. The making also
        // arms the Library's scroll even if the list was closed and made again while the photo view was showing.
        let live = app.get_sel_vp_live();
        let (mut vp_y, view_h) = Source::Library.view(app);
        if !live {
            vp_y = 0.0;
        }
        if view_h > 0.0 && live {
            let mut to = None;
            // A marks tab can already have rows while the outlined photo's marks are still arriving.
            if app.get_lib_sel_opening()
                && (current.is_some() || filter.is_none() || snapshot.review_counts.state != CountState::Counting)
            {
                app.set_lib_sel_opening(false);
                to = Some(current.map_or(0.0, |i| review.lay.recenter(review.lay.row_of(i).0, view_h)));
            }
            // The close reminder's "Open Review": the listed photo nearest the outlined one, in the roll's order.
            if std::mem::take(&mut review.toward) {
                let near = current.or_else(|| s.current.rank(&snapshot).and_then(|rank| nearest(&review.ranks, rank)));
                if let Some(i) = near {
                    to = Some(review.lay.recenter(review.lay.row_of(i).0, view_h));
                }
            }
            if let Some(i) = review.reveal.take().filter(|&i| i < review.ranks.len()) {
                to = review.lay.reveal(review.lay.row_of(i).0, to.unwrap_or(vp_y), view_h).or(to);
            }
            let held = to.unwrap_or(vp_y).clamp(-review.lay.max_scroll(view_h), 0.0);
            if (held - vp_y).abs() > 0.01 {
                Source::Library.scroll_to(app, held);
                vp_y = held;
            }
        }
        let (first, count) = review.lay.window(-vp_y, view_h);
        // The window's photos, bound: read again when the list was made again or the window moved.
        let places = if count == 0 { 0..0 } else {
            let (last, n) = review.lay.places(first + count - 1);
            review.lay.places(first).0..last + n
        };
        if relisted || review.bound_at != places.start || review.bound.len() != places.len() {
            review.bound = match filter {
                Some(filter) => snapshot.review_window(filter, digit, places.clone()),
                None => review.ranks[places.clone()].iter().filter_map(|&rank| snapshot.review_row(rank)).collect(),
            };
            review.bound_at = places.start;
            debug_assert!(review.bound.iter().map(|row| row.rank).eq(review.ranks[places.clone()].iter().copied()), "the window's rows are the list's");
            // Each bound row's picture: the one the panel holds for that photo at that turn, else none yet.
            let held = std::mem::take(&mut review.pics);
            review.pics = review.bound.iter().map(|row| {
                held.iter().find(|pic| pic.rank == row.rank && pic.turns == row.turns).cloned()
                    .unwrap_or(Pic { rank: row.rank, turns: row.turns, ..Default::default() })
            }).collect();
            review.asked = None;
        }
        // THE TILES' PICTURES (see the module's "A tile's picture").
        if let (Some(picture), Some(gear)) = (s.picture.as_mut(), self.gear.as_ref()) {
            let scale = app.window().scale_factor();
            let tile_w = (crate::review_rows::SEL_GRID_W - 2.0 * crate::review_rows::SEL_GRID_PAD_X - crate::review_rows::SEL_COL_GAP) / 2.0;
            let px = [(tile_w * scale).round().max(1.0) as u32, (tile_w * 2.0 / 3.0 * scale).round().max(1.0) as u32];
            let with = (px, (gear.colour)());
            if !review.bound.is_empty() && (review.asked != Some(with) || review.pics.iter().any(|pic| pic.state == PicState::Awaited)) {
                review.asked = Some(with);
                // Nearest the middle of the panel's view first.
                let middle = -vp_y + view_h / 2.0;
                let away = |i: usize| (review.lay.tile_top(review.lay.row_of(review.bound_at + i).0) + SEL_TILE_H / 2.0 - middle).abs();
                let mut order: Vec<usize> = (0..review.bound.len()).collect();
                order.sort_by(|&a, &b| away(a).total_cmp(&away(b)));
                let rows: Vec<ReviewRow> = order.iter().map(|&i| review.bound[i].clone()).collect();
                let answers = picture.panel_thumbs(&snapshot, &rows, with.0, with.1);
                #[cfg(test)]
                { review.asks += 1; }
                for (&i, answer) in order.iter().zip(answers) {
                    let pic = &mut review.pics[i];
                    match answer {
                        crate::roll_panel::PanelImage::Ready(image) => {
                            if pic.id == 0 || pic.image != image {
                                review.pic_id = review.pic_id.wrapping_add(1).max(1);
                                pic.id = review.pic_id;
                                pic.image = image;
                            }
                            pic.state = PicState::Ready;
                        }
                        crate::roll_panel::PanelImage::CloudOnly => pic.state = PicState::Cloud,
                        crate::roll_panel::PanelImage::Failed => pic.state = PicState::Failed,
                        // A picture held is kept until the newer one is there.
                        crate::roll_panel::PanelImage::Pending => pic.state = PicState::Awaited,
                    }
                }
            }
        }
        let model = review.model(app);
        let jump_model = review.jump.model(app);
        let Review { key: list_key, ranks, lay, bound, bound_at, pics, pic_id, rows: written, jump, .. } = &mut *review;
        let (lay, bound, at, pics) = (&*lay, &*bound, *bound_at, &*pics);
        let choice = &s.choice;
        // THE SOURCE, as the writer takes it: a tile's inputs by its place in the list, and what the tile shows.
        let sig = |idx: usize, line: bool| -> Option<Sig> {
            let row = bound.get(idx.checked_sub(at)?)?;
            Some(tile_sig(&snapshot, choice, current, idx, line, row, pics.get(idx - at)))
        };
        let item = |_place: usize, sig: &Sig| -> FilmItem { tile_item(&snapshot, current, &bound[sig.idx - at], pics.get(sig.idx - at), sig) };
        // The window moves by its ends and only a changed tile's row is written again (`review_rows::Rows::write`).
        let window = written.write(&model, lay, (first, count), Kept::Compare, &sig, &item);
        Source::Library.keep_caption_tip(app, &window, written.tiles().map(|sig| sig.idx)); // 2C: the folder's tooltip goes with its tile
        // THE JUMP LIST (see the module's entry): its sampled rows, where they really stand, their photos bound and their
        // tiles.
        let ident = (tab, star, Arc::as_ptr(&snapshot.order.photos) as usize, cancelled);
        let resampled = jump_rows(app, jump, lay.rows(), ident);
        if resampled || relisted {
            if app.get_lib_jump_photos() != ranks.len() as i32 { app.set_lib_jump_photos(ranks.len() as i32); }
            let lines = lay.lines() as i32;
            if app.get_lib_sel_line_count() != lines { app.set_lib_sel_line_count(lines); }
            // The photos the panel holds (a jump made in the list is remembered only while they are unchanged).
            let rows_key = crate::support::review_rows_key(cancelled as u64 ^ ((tab as u64) << 32) ^ ((star as u64 & 0xff) << 40), ranks.as_slice());
            if app.get_lib_rows_key() != rows_key { app.set_lib_rows_key(rows_key); }
            let places = lay.jump_places(&jump.picks, jump.basis);
            let set = |shown: slint::ModelRc<i32>, now: &[i32], write: &dyn Fn(slint::ModelRc<i32>)| {
                if shown.row_count() != now.len() || now.iter().enumerate().any(|(i, &v)| shown.row_data(i) != Some(v)) {
                    write(slint::ModelRc::new(slint::VecModel::from(now.to_vec())));
                }
            };
            set(app.get_lib_jump_lines(), &places.lines, &|m| app.set_lib_jump_lines(m));
            set(app.get_lib_jump_singles(), &places.singles, &|m| app.set_lib_jump_singles(m));
            set(app.get_lib_jump_from_lines(), &places.from_lines, &|m| app.set_lib_jump_from_lines(m));
            // Each entry's photos, bound as the window's are (a held row keeps its walk's worker alive).
            jump.bound = jump.picks.iter().enumerate().flat_map(|(entry, &r)| {
                let (place, n) = lay.places(r);
                let rows = match filter {
                    Some(filter) => snapshot.review_window(filter, digit, place..place + n),
                    None => ranks[place..place + n].iter().filter_map(|&rank| snapshot.review_row(rank)).collect(),
                };
                (place..).zip(rows).map(move |(place, row)| (place, entry, row))
            }).collect();
            // Each bound photo's picture: the one the list holds for that photo at that turn, else none yet.
            let held = std::mem::take(&mut jump.pics);
            jump.pics = jump.bound.iter().map(|(_, _, row)| {
                held.iter().find(|pic| pic.rank == row.rank && pic.turns == row.turns).cloned()
                    .unwrap_or(Pic { rank: row.rank, turns: row.turns, ..Default::default() })
            }).collect();
            jump.rebound = true;
        }
        // THE ENTRIES' PICTURES (see the module's entry "The jump list"): the picture service's jump set, at the entry's
        // largest drawn size, asked only while the list is open, from the entry under the pointer (else the current
        // entry) outward; closed, nothing new is asked and the pictures there stay (its queued reads are withdrawn).
        if let (Some(picture), Some(gear)) = (s.picture.as_mut(), self.gear.as_ref()) {
            let open = app.get_lib_jump_open();
            // An entry at its full zoom in `PhotoJump`: 1.8 times a 3:2 photo the tier's pitch less 6 px high.
            let scale = app.window().scale_factor();
            let th = (app.get_lib_jump_pitch() - 6.0).max(2.0) * 1.8;
            let with = ([(th * 1.5 * scale).round().max(1.0) as u32, (th * scale).round().max(1.0) as u32], (gear.colour)());
            let ask: Option<(Vec<usize>, [u32; 2])> = if open {
                (!jump.bound.is_empty() && (jump.asked != Some(with) || jump.pics.iter().any(|pic| pic.state == PicState::Awaited))).then(|| {
                    let focus = app.get_lib_jump_focus().max(0) as usize;
                    let mut order: Vec<usize> = (0..jump.bound.len()).collect();
                    order.sort_by_key(|&i| jump.bound[i].1.abs_diff(focus));
                    (order, with.0)
                })
            } else if let Some((px, _)) = jump.asked.filter(|_| jump.was_open || jump.rebound) {
                let answered: Vec<usize> = (0..jump.bound.len()).filter(|&i| jump.pics[i].state != PicState::Awaited).collect();
                let mut ranks: Vec<usize> = answered.iter().map(|&i| jump.bound[i].2.rank).collect();
                ranks.sort_unstable();
                (ranks != jump.held).then_some((answered, px))
            } else {
                None
            };
            if let Some((order, px)) = ask {
                jump.asked = Some((px, with.1));
                let rows: Vec<ReviewRow> = order.iter().map(|&i| jump.bound[i].2.clone()).collect();
                jump.held = rows.iter().map(|row| row.rank).collect();
                jump.held.sort_unstable();
                let answers = picture.panel_jump_thumbs(&snapshot, &rows, px, with.1);
                #[cfg(test)]
                {
                    jump.asks += 1;
                    jump.order = rows.iter().map(|row| row.rank).collect();
                    jump.px = Some(px);
                }
                for (&i, answer) in order.iter().zip(answers) {
                    let pic = &mut jump.pics[i];
                    let was = (pic.id, pic.state);
                    match answer {
                        crate::roll_panel::PanelImage::Ready(image) => {
                            if pic.id == 0 || pic.image != image {
                                *pic_id = pic_id.wrapping_add(1).max(1);
                                pic.id = *pic_id;
                                pic.image = image;
                            }
                            pic.state = PicState::Ready;
                        }
                        crate::roll_panel::PanelImage::CloudOnly => pic.state = PicState::Cloud,
                        crate::roll_panel::PanelImage::Failed => pic.state = PicState::Failed,
                        crate::roll_panel::PanelImage::Pending => pic.state = PicState::Awaited,
                    }
                    if was != (pic.id, pic.state) { jump.epoch += 1; }
                }
            }
            jump.was_open = open;
            jump.rebound = false;
        }
        // The entries' tiles: made whole for other rows, else written again where a tile's inputs changed (the list, the
        // outlined photo, the choice or a picture moved).
        let compared = ((*list_key).expect("the list was made"), current, s.choice.revision(), jump.epoch);
        let whole = jump.rows != jump.picks || jump_model.row_count() != jump.picks.len();
        if whole || jump.compared != Some(compared) {
            jump.compared = Some(compared);
            let (held, held_pics) = (&jump.bound, &jump.pics);
            let find = |place: usize| held.iter().position(|(p, _, _)| *p == place).map(|i| (&held[i].2, held_pics.get(i)));
            let jsig = |idx: usize, line: bool| -> Option<Sig> { let (row, pic) = find(idx)?; Some(tile_sig(&snapshot, choice, current, idx, line, row, pic)) };
            let jitem = |_place: usize, sig: &Sig| -> FilmItem { let (row, pic) = find(sig.idx).expect("a bound photo"); tile_item(&snapshot, current, row, pic, sig) };
            let (tiles, sigs): (Vec<_>, Vec<_>) = jump.picks.iter().map(|&r| Rows::row(lay, r, &jsig, &jitem)).unzip();
            if whole || jump.sigs.len() != sigs.len() {
                jump_model.set_vec(tiles);
            } else {
                for (i, (tile, now)) in tiles.into_iter().zip(&sigs).enumerate() {
                    if jump.sigs[i] != *now { jump_model.set_row_data(i, tile); }
                }
            }
            jump.sigs = sigs;
            jump.rows.clone_from(&jump.picks);
        }
        let lines: Vec<f32> = (first..first + count).filter(|&r| lay.line(r)).map(|r| lay.line_y(r)).collect();
        review.set_lines(app, lines);
        Source::Library.publish_window(app, &window);
        // THE LARGE PREVIEW UNDER A RESTING POINTER (see the module's entry).
        let live = app.get_lib_hover_preview_live();
        let hovered = usize::try_from(app.get_lib_sel_hover_idx()).ok();
        let pressed = app.get_lib_sel_hover_press();
        if pressed { app.set_lib_sel_hover_press(false); }
        let escape = std::mem::take(&mut review.preview.escape);
        if hovered.is_none() && review.preview.card.is_none() && !review.preview.asked && review.preview.state == Default::default() {
            return; // nothing rests, nothing is shown: the state the panel is in nearly all of the time
        }
        let now = std::time::Instant::now();
        let since = *review.preview.epoch.get_or_insert(now);
        let next = crate::support::hover_preview_step(&review.preview.state,
            crate::support::HoverInput { hovered, live, pressed_or_esc: pressed || escape, instant: app.get_hover_preview_instant() },
            now.saturating_duration_since(since).as_millis() as u64);
        review.preview.state = next;
        let scale = app.window().scale_factor();
        let size = app.window().size().to_logical(scale);
        let room = crate::support::hover_has_room(size.width);
        if app.get_sel_preview_room() != room { app.set_sel_preview_room(room); }
        // The tile the card is of: its bound row and its own picture (the stand-in until the larger one is there).
        let of = next.shown.filter(|_| live && room).and_then(|place| {
            let i = place.checked_sub(review.bound_at)?;
            Some((review.bound.get(i)?, review.pics.get(i).filter(|pic| pic.id != 0).map(|pic| pic.image.clone())))
        });
        let mut card = None;
        if let (Some(picture), Some(gear)) = (s.picture.as_mut(), self.gear.as_ref()) {
            match of {
                Some((row, tile)) => {
                    // The longest side a card can have in this window, in device pixels: the read's size.
                    let long = [1.5f32, 2.0 / 3.0].into_iter().map(|a| {
                        let photo = crate::support::hover_card(size.width, size.height, a, scale).photo;
                        photo.0.max(photo.1)
                    }).fold(1.0f32, f32::max);
                    let px = (long * scale).round().max(1.0) as u32;
                    let answer = picture.panel_hover(&self.panel_open, &snapshot, Some(row), [px, px], (gear.colour)());
                    review.preview.asked = true;
                    let loading = picture.panel_hover_loading();
                    let shown = match answer {
                        crate::roll_panel::PanelImage::Ready(image) => Some((image, loading)),
                        // Not there yet: the tile's own picture stands in, as the reference's thumbnail does.
                        crate::roll_panel::PanelImage::Pending => tile.map(|image| (image, true)),
                        // A failed read keeps what is in hand and says nothing; a file only in the cloud is not read.
                        crate::roll_panel::PanelImage::Failed | crate::roll_panel::PanelImage::CloudOnly => tile.map(|image| (image, false)),
                    };
                    card = shown.map(|(image, loading)| {
                        let pixels = image.size();
                        let aspect = pixels.width as f32 / pixels.height.max(1) as f32;
                        (image, loading, crate::support::hover_card(size.width, size.height, aspect, scale).card)
                    });
                }
                None if review.preview.asked => {
                    picture.panel_hover(&self.panel_open, &snapshot, None, [1, 1], (gear.colour)());
                    review.preview.asked = false;
                }
                None => {}
            }
        }
        review.preview.show(app, card);
    }
}

impl RollView {
    /// Escape with the large preview shown over the Library: it goes at the next frame and stays away until the
    /// pointer moves on (`roll_choice.rs`, `escape`).
    pub(crate) fn review_preview_escape(&mut self) {
        self.review.preview.escape = true;
    }
    /// The Library was just left with its session kept (the photo view is shown): the large preview goes with it
    /// (the roll's picture service lets go of its request itself when it is parked).
    pub(super) fn review_parked(&mut self, app: &MainWindow) {
        self.review.preview = Preview { card: self.review.preview.card.take(), ..Default::default() };
        self.review.preview.show(app, None);
    }
}

/// The place in `ranks` (ascending) of the rank nearest `rank`: the earlier one of two as near.
fn nearest(ranks: &[usize], rank: usize) -> Option<usize> {
    match ranks.binary_search(&rank) {
        Ok(place) => Some(place),
        Err(0) => (!ranks.is_empty()).then_some(0),
        Err(place) if place == ranks.len() => Some(place - 1),
        Err(place) => Some(if rank - ranks[place - 1] <= ranks[place] - rank { place - 1 } else { place }),
    }
}

impl RollView {
    /// The close reminder's "Open Review" opened the panel over the Library on its Rotated tab: at the next frame it
    /// stands at the listed photo nearest the outlined one, in the roll's order (the owner, 24 November 2026: "maybe
    /// scroll to the closest photo"), through the panel's one scroll channel.
    pub(crate) fn review_toward_outline(&mut self) {
        self.review.toward = true;
    }
    /// THE PIN OVER THE LIBRARY (the owner, 22 November 2026: "all arrow keys browse the review panel, mouse wheel scrolls
    /// the library"; "The review panel is similar to a 2-column grid"). While the panel is open and shown, its pin is on
    /// and its list is not empty, a key of the roll steps through the panel's list instead: Left and Right to the photo
    /// before and after, Up and Down one ROW of the two-column list (the same column of the row above or below, or that
    /// row's lone tile; a folder line is no row), Home and End to its first and last. From an outlined photo that is not
    /// on the list, a step goes to the nearest list photo that way in the roll's order (the reference's rule,
    /// `review_pin::next_photo`). The outline goes there (the caller moves the roll just enough) and the panel brings
    /// the tile into view at the next frame. `None`: the key is the roll's (Enter always is). `Some(None)`: pinned, and
    /// the key cannot move.
    pub(super) fn review_key(&mut self, app: &MainWindow, snapshot: &Arc<RollSnapshot>, key: roll_keys::Key) -> Option<Option<usize>> {
        use roll_keys::Key;
        if key == Key::Enter || !app.get_sel_open() || app.get_immersive() || !app.get_sel_pin() {
            return None;
        }
        let review = &mut self.review;
        if review.ranks.is_empty() || !review.listed.as_ref().is_some_and(|o| Arc::ptr_eq(o, &snapshot.order.photos)) {
            return None;
        }
        let s = self.session.as_mut()?;
        let (list, lay, at) = (&review.ranks, &review.lay, s.current.rank(snapshot));
        let place = at.and_then(|rank| list.binary_search(&rank).ok());
        let last = list.len() - 1;
        // The tile of the row `by` rows away, in the same column (or that row's last tile).
        let row_step = |p: usize, down: bool| -> Option<usize> {
            let (row, column) = lay.row_of(p);
            let to = if down { (row + 1 < lay.rows()).then_some(row + 1)? } else { row.checked_sub(1)? };
            let (first, n) = lay.places(to);
            Some(first + column.min(n - 1))
        };
        let to = match (key, place, at) {
            (Key::Home, ..) => Some(0),
            (Key::End, ..) => Some(last),
            (Key::Left, Some(p), _) => p.checked_sub(1),
            (Key::Right, Some(p), _) => (p < last).then_some(p + 1),
            (Key::Up, Some(p), _) => row_step(p, false),
            (Key::Down, Some(p), _) => row_step(p, true),
            (Key::Left | Key::Up, None, Some(rank)) => list.partition_point(|&r| r < rank).checked_sub(1),
            (Key::Right | Key::Down, None, Some(rank)) => Some(list.partition_point(|&r| r <= rank)).filter(|&p| p <= last),
            _ => None,
        };
        let Some(to) = to.filter(|&to| Some(to) != place) else { return Some(None) };
        let rank = list[to];
        s.current = roll_keys::Current::Photo(snapshot.order.photos[rank]);
        review.reveal = Some(to);
        Some(Some(rank))
    }
}

impl RollView {
    /// ONE CLICK ON A TILE OF THE PANEL (the owner, 17 November 2026: "one click jumps to the part of library"): the
    /// outline goes to the photo and the roll moves just enough to show its tile, as an arrow key does; on Months and
    /// Years the card that holds it is brought into view. The selection is not touched.
    fn review_jump(&mut self, app: &MainWindow, idx: i32) {
        let Some((shown, row)) = self.review_bound(idx) else { return };
        let Some(photo) = row.rebind(&shown).map(|p| p.key()) else { return };
        let Some(&rank) = shown.order.ranks.get(&photo) else { return };
        let Some(s) = self.session.as_mut() else { return };
        s.current = roll_keys::Current::Photo(photo);
        self.moved_to(app, &shown, rank);
    }
    /// A Ctrl (toggle), Shift (run, replacing) or Ctrl+Shift (run, adding) click on a tile of the panel: the reference's
    /// gesture on the roll's selection, a run walking THE PANEL'S order (`Choice::range_in`). Refused while a dialog is
    /// up or a photo is opening; on Months and Years it works as on Days, the tile being seen (the owner, 24 November
    /// 2026: "4B"; `choice::Asker::PanelTile`).
    fn review_choose(&mut self, app: &MainWindow, idx: i32, ctrl: bool, shift: bool) {
        let Some(shown) = self.choosing(app, choice::Asker::PanelTile) else { return };
        let Some((snapshot, row)) = self.review_bound(idx) else { return };
        if !Arc::ptr_eq(&shown, &snapshot) || !(ctrl || shift) { return; }
        let Some(photo) = row.rebind(&shown).map(|p| p.key()) else { return };
        let listed = self.review.listed.as_ref().is_some_and(|o| Arc::ptr_eq(o, &shown.order.photos));
        let s = self.session.as_mut().expect("choosing has a session");
        let current = s.current.rank(&shown);
        if ctrl && !shift {
            s.choice.toggle(&shown, photo);
        } else if listed && self.review.ranks.get(idx as usize) == shown.order.ranks.get(&photo) {
            s.choice.range_in(&shown, &self.review.ranks, current, idx as usize, ctrl);
        } else {
            return;
        }
        self.chosen_changed(app);
    }
}

/// Wires what a person does on a tile of the panel in the Library (once, where the roll is made; the tile's menu is
/// `roll_menu.rs`'s): the plain click, the choosing clicks, the double click (the photo opens in the photo view through
/// the bound photo's way into the opening engine, `roll_open::open_review_photo`, the first click having gone to it) and
/// a star or a corner badge (ONE photo, the tile's bound photo, through the same entry as the roll's keys and badges,
/// `roll_marks::act`: the manager, the badges, one Undo record; silent, as the reference's tile).
pub(crate) fn wire(app: &MainWindow, roll: &Rc<std::cell::RefCell<RollView>>, notices: Rc<std::cell::RefCell<Vec<NotifEntry>>>) {
    let (aw, r) = (app.as_weak(), roll.clone());
    app.on_review_lib_jump(move |idx| {
        let Some(app) = aw.upgrade() else { return };
        if app.get_modal_open() || app.get_opening_photo() { return; }
        if let Ok(mut view) = r.try_borrow_mut() { view.review_jump(&app, idx); }
    });
    let (aw, r) = (app.as_weak(), roll.clone());
    app.on_review_lib_gesture(move |idx, ctrl, shift| {
        let Some(app) = aw.upgrade() else { return };
        if let Ok(mut view) = r.try_borrow_mut() { view.review_choose(&app, idx, ctrl, shift); }
    });
    let (aw, r) = (app.as_weak(), roll.clone());
    app.on_review_lib_open(move |idx| {
        let Some(app) = aw.upgrade() else { return };
        if app.get_modal_open() || app.get_opening_photo() { return; }
        let at = r.try_borrow().ok().and_then(|view| view.review_bound(idx));
        if let Some((shown, row)) = at { crate::roll_open::open_review_photo(&shown, row.photo()); }
    });
    let (aw, r) = (app.as_weak(), roll.clone());
    app.on_review_lib_mark(move |idx, action| {
        let Some(app) = aw.upgrade() else { return };
        let Some(ask) = MarkAsk::of_action(action.as_str()) else { return };
        if app.get_modal_open() { return; }
        let photo = r.try_borrow().ok().and_then(|view| view.review_bound(idx)).map(|(_, row)| row.photo().for_mark());
        // A star of the tile clears on the same star, as the reference's tile (`row.a.rating == v ? 0 : v`).
        if let Some(photo) = photo { marks::act(&app, &r, &photo, ask, true, &notices); }
    });
}

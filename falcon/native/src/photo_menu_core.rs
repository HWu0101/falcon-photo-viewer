//! THE PHOTO MENU'S PARTS THAT NEED ONLY THE WINDOW (the clean-up's step 1.6): the sources and their rules, the rows
//! and their orders, the facts of an open menu, THE DOOR that keeps them ([`open`], [`State`]), what each row shows
//! ([`view`]), what the menu's width rule measures ([`measure`]), and the wiring of the window's row model and its two
//! questions ([`wire_view`]). How the menu works is the header of the feature's file, `photo_menu.rs`, which adds what
//! each row does (`perform`) and re-exports this.
//!
//! WHY THE CUT IS HERE: everything in this file needs only the window (`falcon_ui`, `slint`) and one word lookup,
//! `crate::i18n::tr`; what a row does needs the app's handlers, the roll's types and the window's callbacks to them.
//! The picture lanes (`platform-tests/stage_look.rs`) draw both menus from these rows, so they compile this file as it
//! stands, with an English stand-in for the lookup, wire it with [`wire_view`] and open every menu through the same
//! door as the app: no lane writes a row's words itself. The lanes are built with `cfg(test)` on, so the rows are
//! mounted from the feature's file, not from here, and a row's set-up uses the test-only [`set_facts`] and [`show`].

use std::cell::RefCell;
use std::rc::Rc;

use falcon_ui as ui;
use slint::{Model, SharedString, VecModel};
use ui::{MainWindow, MenuRowKind};

/// Where the open menu was opened from. The photo view's four sites (the stage, a filmstrip thumb, a grid tile, a
/// Compare half) open the photo menu; a Review tile in the photo view opens the Review tile's menu; over the Library a
/// roll tile opens the photo menu and a Review tile the Review tile's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    PhotoView,
    ReviewTile,
    LibraryTile,
    LibraryReviewTile,
}

impl Source {
    /// The source's table.
    pub(crate) fn rules(self) -> &'static SourceRules {
        match self {
            Source::PhotoView => &PHOTO_VIEW,
            Source::ReviewTile => &REVIEW_TILE,
            Source::LibraryTile => &LIBRARY_TILE,
            Source::LibraryReviewTile => &LIBRARY_REVIEW_TILE,
        }
    }

    /// Opened over the Library (the door keeps the roll's facts, [`MenuFacts::roll`], for these two only).
    pub(crate) fn library(self) -> bool {
        matches!(self, Source::LibraryTile | Source::LibraryReviewTile)
    }
}


impl Source {
    /// The source opens the Review tile's menu (the mount `sctxmenu`), else the photo menu (`ctxmenu`).
    pub(crate) fn review_menu(self) -> bool {
        matches!(self, Source::ReviewTile | Source::LibraryReviewTile)
    }

    /// The source a menu is opened as: the Review tile's menu or the photo menu, over the Library or not.
    pub(crate) fn of(review_menu: bool, library: bool) -> Source {
        match (review_menu, library) {
            (false, false) => Source::PhotoView,
            (true, false) => Source::ReviewTile,
            (false, true) => Source::LibraryTile,
            (true, true) => Source::LibraryReviewTile,
        }
    }
}

/// One row of the menus. A command whose single and counted forms are two elements in the markup (Flag and "Flag 3")
/// is ONE row here, whose words follow [`MenuFacts::plural`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub(crate) enum Row {
    Header,
    Separator,
    Rating,
    Flag,
    Reject,
    Unmark,
    /// "Delete N photos…": the counted menu only.
    DeleteSelected,
    Undo,
    Redo,
    Select,
    SelectAll,
    ClearSelection,
    SelectNew,
    CompareA,
    CompareB,
    CopyFinished,
    CopyRaw,
    CopyBoth,
    ZoomToFit,
    RotateRight,
    RotateLeft,
    InfoPanel,
    Immersive,
    ViewExif,
    Reveal,
    /// "Delete this photo": in the single and the counted menu.
    DeleteThis,
    OpenInPhotoView,
    /// "Copy path": the photo's path (its JPG's, else its RAW's), or every chosen photo's, one a line.
    CopyPath,
}

impl Row {
    pub(crate) const ALL: [Row; 28] = [
        Row::Header, Row::Separator, Row::Rating, Row::Flag, Row::Reject, Row::Unmark, Row::DeleteSelected, Row::Undo,
        Row::Redo, Row::Select, Row::SelectAll, Row::ClearSelection, Row::SelectNew, Row::CompareA, Row::CompareB,
        Row::CopyFinished, Row::CopyRaw, Row::CopyBoth, Row::ZoomToFit, Row::RotateRight, Row::RotateLeft,
        Row::InfoPanel, Row::Immersive, Row::ViewExif, Row::Reveal, Row::DeleteThis, Row::OpenInPhotoView, Row::CopyPath,
    ];

    /// The row a model entry or the callback names (`MenuRowDef.row`).
    pub(crate) fn from_index(i: i32) -> Option<Row> {
        usize::try_from(i).ok().and_then(|i| Row::ALL.get(i).copied())
    }

    /// SWITCHED OFF WHILE THE LIBRARY IS SHOWN, the one list: "Zoom to fit" and the info panel row are greyed and a
    /// press of either does nothing in every place of the Library that offers it, its full view included: the tile's
    /// menu ([`view`]) and the Mac's View menu (`view_rows::ViewRow::off_in_library`, read by `roll_menubar.rs` and
    /// `roll_view_rows.rs`); their keys do nothing there (`keyboard.rs`). The owner, 13 December 2026: "16 only C works
    /// the other 2 are disabled for now as currently they do not make sense in library view, but may revisit this
    /// decision later", and "16 gray out the 2 features in other places like context menu too". The photo view is
    /// unchanged.
    pub(crate) const fn off_in_library(self) -> bool {
        matches!(self, Row::ZoomToFit | Row::InfoPanel)
    }

    fn kind(self) -> MenuRowKind {
        match self {
            Row::Header => MenuRowKind::Header,
            Row::Separator => MenuRowKind::Separator,
            Row::Rating => MenuRowKind::Rating,
            _ => MenuRowKind::Item,
        }
    }
}

// `Row::ALL` holds each row at its own place, so `from_index` answers the row a model entry was made from.
const _: () = {
    let mut i = 0;
    while i < Row::ALL.len() {
        assert!(Row::ALL[i] as usize == i, "photo_menu::Row::ALL: a row out of the enum's order");
        i += 1;
    }
};

use Row as R;

/// The photo menu's order (the mount `ctxmenu`). No separator between the rating row and Flag: the owner's ruling Q31,
/// "the ratings row moves DOWN into the same category as flag/reject". View EXIF beside Reveal: "move the view EXIF to
/// the same category as open in Explorer" (the owner's ruling, items 2 and 3 of the wave that also moved "Show log
/// file" to Settings → Developer). "Copy path" directly after Select all with a separator under it: the owner's board
/// (15 November 2026, card 19, "beside Select all", drawn with a separator under the row; 30 November, asked whether to
/// add the row to both menus: "yes").
const PHOTO_ORDER: &[Row] = &[
    R::Header, R::Separator,
    R::Rating, R::Flag, R::Reject, R::Unmark, R::DeleteSelected, R::Separator,
    R::Undo, R::Redo, R::Separator,
    R::Select, R::SelectAll, R::CopyPath, R::Separator, R::ClearSelection, R::SelectNew, R::Separator,
    R::CompareA, R::CompareB, R::Separator,
    R::CopyFinished, R::CopyRaw, R::CopyBoth, R::Separator,
    R::ZoomToFit, R::RotateRight, R::RotateLeft, R::InfoPanel, R::Immersive, R::Separator,
    R::ViewExif, R::Reveal, R::Separator,
    R::DeleteThis,
];

/// The Review tile's menu's order (the mount `sctxmenu`): the rating row heads the group whose other rows mark photos
/// (the same ruling Q31), so the group's place on the glass does not move between the single and the counted menu.
/// "Copy path" after Select all, as in the photo menu (the same component).
const REVIEW_ORDER: &[Row] = &[
    R::Header, R::Separator,
    R::CompareA, R::CompareB, R::Separator,
    R::CopyFinished, R::CopyRaw, R::CopyBoth, R::Separator,
    R::OpenInPhotoView, R::Select, R::SelectAll, R::CopyPath, R::Separator, R::ClearSelection, R::SelectNew, R::Separator,
    R::Rating, R::Flag, R::Reject, R::Unmark, R::DeleteSelected, R::Separator,
    R::Undo, R::Redo, R::Separator,
    R::RotateRight, R::RotateLeft, R::ViewExif, R::Reveal, R::Separator,
    R::DeleteThis,
];

/// WHAT DIFFERS BETWEEN THE MENUS TODAY, declared once per source. Everything not named here is the same in every
/// source. The content differences are kept EXACTLY as the two menus' markup has them; aligning them is the owner's.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SourceRules {
    /// The rows in the order the menu draws them: the photo menu's or the Review tile's menu's (two orders today).
    pub order: &'static [Row],
    /// Zoom to fit, Info panel and Immersive: the photo menu has these three rows, the Review tile's menu does not.
    pub view_rows: bool,
    /// "Open in Photo View": only the Review tile's menu over the Library has it.
    pub open_in_photo_view: bool,
    /// Difference 1 (today's behaviour, the owner's to align): the counted Flag row ("Flag 3") shows its key only
    /// while the selection is armed (the photo menu), or always (the Review tile's menu).
    pub flag_key_only_while_armed: bool,
    /// Difference 2 (today's, the owner's to align): the same for the counted Reject row.
    pub reject_key_only_while_armed: bool,
    /// Difference 3 (today's, the owner's to align): the same for the counted Unmark row.
    pub unmark_key_only_while_armed: bool,
    /// Difference 4 (today's, the owner's to align): over the Library, Select all needs the Review panel to have rows
    /// (`rv-row-count > 0`) in the Review tile's menu, not in the photo menu.
    pub select_all_needs_rows: bool,
    /// Difference 5 (today's, the owner's to align): Select's click tells the selection it came from the panel
    /// (`sel-gesture(.., 0, true)`, the Review tile's menu) or not (`false`, the photo menu). With
    /// the toggle (kind 0) the argument changes nothing today. Read by `perform`, not by [`view`].
    pub select_from_panel: bool,
    /// View EXIF and Reveal act on the site's own target ([`MenuFacts::target`]: -1 on the stage, the photo shown when
    /// the row acts), as the photo menu's do (`ctx-target`); the Review tile's menu acts on its tile's photo
    /// ([`MenuFacts::idx`], its site's `sel-ctx-idx`) in every row. Read by `perform`, not by [`view`].
    pub site_target: bool,
    // Difference 6 of MENUS-MAP 2c is no difference: View EXIF's click passes the same WINDOW point from both menus
    // (`ctx-y + content-top`, `sel-ctx-y`).
}

impl SourceRules {
    /// Whether the source has this row at all ([`rows`] leaves the others out).
    pub(crate) fn has(&self, row: Row) -> bool {
        match row {
            Row::ZoomToFit | Row::InfoPanel | Row::Immersive => self.view_rows,
            Row::OpenInPhotoView => self.open_in_photo_view,
            _ => true,
        }
    }
}

/// A Compare half, the stage, a filmstrip thumb or a grid tile in the photo view: the photo menu.
pub(crate) const PHOTO_VIEW: SourceRules = SourceRules {
    order: PHOTO_ORDER,
    view_rows: true,
    open_in_photo_view: false,
    flag_key_only_while_armed: true,
    reject_key_only_while_armed: true,
    unmark_key_only_while_armed: true,
    select_all_needs_rows: false,
    select_from_panel: false,
    site_target: true,
};

/// A tile of the Review panel in the photo view: the Review tile's menu.
pub(crate) const REVIEW_TILE: SourceRules = SourceRules {
    order: REVIEW_ORDER,
    view_rows: false,
    open_in_photo_view: false,
    flag_key_only_while_armed: false,
    reject_key_only_while_armed: false,
    unmark_key_only_while_armed: false,
    select_all_needs_rows: true,
    select_from_panel: true,
    site_target: false,
};

/// A tile of the Library's roll: the photo menu.
pub(crate) const LIBRARY_TILE: SourceRules = SourceRules {
    order: PHOTO_ORDER,
    view_rows: true,
    open_in_photo_view: false,
    flag_key_only_while_armed: true,
    reject_key_only_while_armed: true,
    unmark_key_only_while_armed: true,
    select_all_needs_rows: false,
    select_from_panel: false,
    site_target: true,
};

/// A tile of the Review panel over the Library: the Review tile's menu.
pub(crate) const LIBRARY_REVIEW_TILE: SourceRules = SourceRules {
    order: REVIEW_ORDER,
    view_rows: false,
    open_in_photo_view: true,
    flag_key_only_while_armed: false,
    reject_key_only_while_armed: false,
    unmark_key_only_while_armed: false,
    select_all_needs_rows: true,
    select_from_panel: true,
    site_target: false,
};

/// The Library's selection facts of an open menu. Over the open folder the rows read the photo view's own selection
/// instead (the live terms `count-selected`, `bulk-uniform-rating`, Compare and immersive), so the open folder's facts
/// have none ([`MenuFacts::roll`] is `None`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct RollFacts {
    /// Something is chosen in the roll.
    pub armed: bool,
    pub count: i32,
    /// The chosen photos' common rating, or -1.
    pub uniform: i32,
    /// A counted Flag would set the flag (some chosen photo has none), and the same for Reject: the direction the
    /// counted rows' words say (`support::bulk_mark_sets` over the chosen photos' own values).
    pub flag_sets: bool,
    pub reject_sets: bool,
    /// Choosing can happen now (no dialog, no photo opening).
    pub choose: bool,
    /// The photos of the Library's shown list (the two Compare rows need two).
    pub photos: usize,
}

/// EVERY FACT OF ONE OPEN MENU, built by its source at the open with a full struct literal and kept by the door
/// ([`open`]) in its [`State`]: the rows draw them ([`view`]) and act on them ([`perform`](crate::photo_menu::perform));
/// no window property holds one. No `Default`: a fact a source forgets does not compile.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MenuFacts {
    /// The photo's index in the open folder (the populate resolves the stage's -1 to the photo shown). The Review
    /// tile's site writes the same index into `sel-ctx-idx` after its populate. Over the Library: -1 (no photo of the
    /// open folder; no row the Library offers reads it).
    pub idx: i32,
    /// The open site's own target (-1 = the photo shown, on the stage), as the site handed it to the populate. Over
    /// the Library: -1; on a Review tile: the populate's index (no row of those menus reads it).
    pub target: i32,
    /// The header: the photo's name, or the counted subject.
    pub header: SharedString,
    /// The photo's rating.
    pub rating: i32,
    /// The photo is flagged.
    pub flag: bool,
    /// The photo is rejected.
    pub reject: bool,
    /// The photo is a PROVEN animated GIF (the owner's ruling D25: the playback lane cannot turn one, so the single
    /// rotate rows grey and the keys say why): the photo view's verdict, by its place in the list, or over the Library by
    /// the photo's folder and name (`roll_turns::proven_animated`).
    pub rotate_blocked: bool,
    /// The photo has a finished image (JPG and its kin).
    pub has_finished: bool,
    /// The photo has a RAW file.
    pub has_raw: bool,
    /// "Copy JPG" and its kin.
    pub copy_fmt_label: SharedString,
    /// Which copy row wears the copy key (the selection's when counted), or -1.
    pub rank_mode: i32,
    /// "Delete this photo…" promises a dialog (R27: a card, a stick or an online-only photo asks; a fixed disk does not).
    pub delete_asks: bool,
    /// The photo is part of the selection.
    pub tile_selected: bool,
    /// The menu acts on the selection (the photo is selected, and more than one is).
    pub plural: bool,
    /// "Clear selection (12)".
    pub clear_sel_label: SharedString,
    /// "Flag 3" / "Unflag 3".
    pub bulk_flag_label: SharedString,
    /// "Reject 3" / "Un-reject 3".
    pub bulk_reject_label: SharedString,
    /// "Unmark 3".
    pub bulk_unmark_label: SharedString,
    /// "Copy JPG (3)".
    pub bulk_copy_fin_label: SharedString,
    /// "Copy RAW (2)".
    pub bulk_copy_raw_label: SharedString,
    /// "Copy both (3)".
    pub bulk_copy_both_label: SharedString,
    /// Some selected photo has a finished image.
    pub bulk_copy_fin_on: bool,
    /// Some selected photo has a RAW file.
    pub bulk_copy_raw_on: bool,
    /// The selection has both (some finished image and some RAW).
    pub bulk_copy_both_on: bool,
    /// "Delete 3 photos…".
    pub bulk_delete_label: SharedString,
    /// "Rotate 3 right".
    pub bulk_rot_cw_label: SharedString,
    /// "Rotate 3 left".
    pub bulk_rot_ccw_label: SharedString,
    /// "Reveal 3 in Explorer".
    pub reveal_label: SharedString,
    /// "Rating", or "Rate 3" while counted.
    pub rate_label: SharedString,
    /// The open folder holds Falcon's export record ("Select new / edited" compares with it). `None` over the Library,
    /// where no one folder's record decides the row: a press reads the record of every folder the Library shows.
    pub has_manifest: Option<bool>,
    /// "Select new / edited", or the words that say why it is greyed.
    pub sel_new_label: SharedString,
    /// Opened over the Library: the roll's selection facts.
    pub roll: Option<RollFacts>,
    /// THE OPEN POINT, as the site handed it with the facts: the photo menu's in the content's coordinates (`ctx-x`,
    /// `ctx-y`), the Review tile's menu's in the window's (`sel-ctx-x`, `sel-ctx-y`). View EXIF pins its panel there
    /// (`photo_menu::open_point`); the mounts anchor on the window's own two.
    pub point: (f32, f32),
}

/// THE DOOR: every open of the photo menu or the Review tile's menu hands its facts here (the open folder's populate,
/// `clipboard::populate`; the Library's, `roll_menu.rs` `RollView::menu_for`). Keeps them with the source in [`State`]
/// (the one place they are kept, read by the rows and by every row's action), refills each mount's row model with the
/// rows its menu shows over these facts (only a model whose rows differ: a refill re-creates every row) and steps
/// `photo-menu-rev`, so every row and the width rule are asked again. Each mount has its own model, as each menu had
/// its own rows before step (c): a mount never draws the other menu's rows.
pub(crate) fn open(app: &MainWindow, source: Source, facts: MenuFacts) {
    debug_assert_eq!(source.library(), facts.roll.is_some(), "photo_menu::open: the Library's sources, and only they, carry the roll's facts");
    let rows_model = app.get_photo_menu_rows();
    if let Some(state) = rows_model.as_any().downcast_ref::<State>() {
        for (review, model) in [(false, &state.rows), (true, &*state.review_rows)] {
            let defs: Vec<ui::MenuRowDef> = shown_rows(Source::of(review, source.library()), &facts)
                .map(|row| ui::MenuRowDef { kind: row.kind(), row: row as i32 })
                .collect();
            if !model.iter().eq(defs.iter().cloned()) {
                model.set_vec(defs);
            }
        }
        *state.open.borrow_mut() = Some((source, facts));
    }
    app.set_photo_menu_rev(app.get_photo_menu_rev().wrapping_add(1));
}

/// The source and the facts of the last menu opened through the door (None before the first, or on a window
/// [`wire_view`] never ran on): what the rows draw and what every row's action, the current-menu check and the header's
/// copy read.
pub(crate) fn opened(app: &MainWindow) -> Option<(Source, MenuFacts)> {
    let rows_model = app.get_photo_menu_rows();
    rows_model.as_any().downcast_ref::<State>().and_then(|s| s.open.borrow().clone())
}

/// The rows a source has, in its order.
pub(crate) fn rows(source: Source) -> impl Iterator<Item = Row> {
    let rules = source.rules();
    rules.order.iter().copied().filter(move |row| rules.has(*row))
}

/// Whether the open menu shows the row: the source has it, and "Delete N photos…" only while the menu is counted.
pub(crate) fn shown(row: Row, source: Source, facts: &MenuFacts) -> bool {
    source.rules().has(row) && (row != Row::DeleteSelected || facts.plural)
}

/// The rows the open menu shows, in its order: the row model the door publishes. A row that is not shown is left out
/// of the model, never drawn empty: an empty row would still take the menu body's spacing.
pub(crate) fn shown_rows(source: Source, facts: &MenuFacts) -> impl Iterator<Item = Row> + '_ {
    rows(source).filter(move |row| shown(*row, source, facts))
}

/// The door's state, and the photo menu's row model (`photo-menu-rows`): the photo menu's rows, the Review tile's
/// menu's (`review-menu-rows`), and beside them the source and the facts of the menu last opened, and the roll's
/// handlers of the Library's rows (kept here for `photo_menu.rs`, which knows their type: this file needs only the
/// window).
pub(crate) struct State {
    rows: VecModel<ui::MenuRowDef>,
    review_rows: Rc<VecModel<ui::MenuRowDef>>,
    open: RefCell<Option<(Source, MenuFacts)>>,
    handlers: RefCell<Option<Rc<dyn std::any::Any>>>,
}

impl Model for State {
    type Data = ui::MenuRowDef;
    fn row_count(&self) -> usize {
        self.rows.row_count()
    }
    fn row_data(&self, row: usize) -> Option<ui::MenuRowDef> {
        self.rows.row_data(row)
    }
    fn model_tracker(&self) -> &dyn slint::ModelTracker {
        self.rows.model_tracker()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Sets the two row models (the door's [`State`] and its Review tile's menu's) and the rows' two questions,
/// `photo-menu-view` and `photo-menu-measure`, once, straight after `MainWindow::new()` (`photo_menu::wire`, which the app and the test rig's `bare` call; a picture
/// lane calls this alone): a binding that asked a callback before its handler was set would keep the empty answer.
/// A second call leaves the first's state as it is.
pub(crate) fn wire_view(app: &MainWindow) {
    if app.get_photo_menu_rows().as_any().downcast_ref::<State>().is_some() {
        return;
    }
    let state = Rc::new(State {
        rows: VecModel::default(),
        review_rows: Rc::new(VecModel::default()),
        open: RefCell::new(None),
        handlers: RefCell::new(None),
    });
    app.set_photo_menu_rows(slint::ModelRc::from(state.clone()));
    app.set_review_menu_rows(slint::ModelRc::from(state.review_rows.clone()));
    let kept = state.clone();
    // A mount asks as its own menu (`review`), over the facts of the menu last opened, over the Library or not.
    app.on_photo_menu_view(move |review, row, live| match (kept.open.borrow().as_ref(), Row::from_index(row)) {
        (Some((source, facts)), Some(row)) => view(row, Source::of(review, source.library()), facts, &live),
        _ => blank(false),
    });
    app.on_photo_menu_measure(move |_live| match state.open.borrow().as_ref() {
        Some((source, facts)) => measure(*source, facts),
        None => ui::MenuMeasure::default(),
    });
}

/// Keeps the roll's handlers with the door's state (`photo_menu::library`; none on a window [`wire_view`] never ran on).
pub(crate) fn keep_handlers(app: &MainWindow, handlers: Rc<dyn std::any::Any>) {
    if let Some(state) = app.get_photo_menu_rows().as_any().downcast_ref::<State>() {
        *state.handlers.borrow_mut() = Some(handlers);
    }
}

/// The roll's handlers the door's state keeps.
pub(crate) fn handlers(app: &MainWindow) -> Option<Rc<dyn std::any::Any>> {
    app.get_photo_menu_rows().as_any().downcast_ref::<State>().and_then(|s| s.handlers.borrow().clone())
}

fn tr(english: &'static str) -> SharedString {
    crate::i18n::tr(english).into()
}

/// A row with nothing in it, available (a `MenuItem`'s defaults).
fn blank(shown: bool) -> ui::MenuRowView {
    ui::MenuRowView {
        shown,
        text: SharedString::new(),
        shortcut: SharedString::new(),
        enabled: true,
        bold: false,
        checked: false,
        icon: 0,
        icon_on: false,
        danger_on: false,
        pill: false,
        stars: 0,
    }
}

/// The key, or none.
fn key_if(teach: bool, key: &SharedString) -> SharedString {
    if teach { key.clone() } else { SharedString::new() }
}

/// The selection is armed for the menu's counted rows: the roll's over the Library, else the photo view's (something
/// selected, not in Compare, not immersive: `bulk-actions-armed`, the keys' own gate).
fn armed(f: &MenuFacts, live: &ui::MenuLive) -> bool {
    f.roll.as_ref().map_or(live.count_selected > 0 && !live.compare && !live.immersive, |r| r.armed)
}

/// The rating row asks for the selection's rating: armed, and the photo is chosen (ORANGE-2: armed alone, a star row on
/// an UNSELECTED photo beside a selection would rate the selection, the photo under the pointer in neither scope).
pub(crate) fn rate_armed(f: &MenuFacts, live: &ui::MenuLive) -> bool {
    armed(f, live) && f.tile_selected
}

/// WHAT ONE ROW SHOWS AND WHETHER IT IS AVAILABLE, for a source, the open menu's facts and the live terms: each arm is
/// what the menu draws (the one `PhotoMenu` component binds every look of a row to these fields). Every source offers
/// every row it has (the owner, 7 December 2026: "DO NOT ADD UNNECESSARY RESTRICTIONS!"); over the Library a row reads
/// the roll's facts ([`MenuFacts::roll`], which the door checks the Library's sources, and only they, carry).
pub(crate) fn view(row: Row, source: Source, facts: &MenuFacts, live: &ui::MenuLive) -> ui::MenuRowView {
    let rules = source.rules();
    let f = facts;
    let roll = f.roll.as_ref();
    let k = &live.keys;
    // The facts derived from the facts and the live terms: the counted rows' gate, the selection's count and common
    // rating (the roll's over the Library), the rating row's arming, and the selection gesture's own gate
    // (`sel-gesture-kind(true, false) >= 0`: not opening, not in Compare, not immersive, no dialog).
    let armed = armed(f, live);
    let count = roll.map_or(live.count_selected, |r| r.count);
    let uniform = roll.map_or(live.uniform, |r| r.uniform);
    let rate_armed = rate_armed(f, live);
    let gesture = !(live.opening || live.compare || live.immersive || live.modal);
    let mut v = blank(shown(row, source, f));
    match row {
        Row::Header => {
            v.text = f.header.clone();
            v.enabled = !f.plural && !f.header.is_empty(); // clickable: the one name can be copied
        }
        Row::Separator => {}
        Row::Rating => {
            v.icon = 21;
            v.text = f.rate_label.clone();
            v.bold = f.plural; // the label's weight: 700 while counted
            v.pill = rate_armed && !f.plural;
            v.stars = if rate_armed { uniform } else { f.rating };
        }
        Row::Flag => {
            v.icon = 3;
            if f.plural {
                v.text = f.bulk_flag_label.clone();
                v.bold = true;
                v.enabled = armed;
                v.shortcut = key_if(!rules.flag_key_only_while_armed || armed, &k.flag);
            } else {
                v.text = tr("Flag");
                v.checked = f.flag;
                v.icon_on = f.flag;
                v.shortcut = k.flag.clone();
            }
        }
        Row::Reject => {
            v.icon = 4;
            if f.plural {
                v.text = f.bulk_reject_label.clone();
                v.bold = true;
                v.enabled = armed;
                v.shortcut = key_if(!rules.reject_key_only_while_armed || armed, &k.reject);
            } else {
                v.text = tr("Reject");
                v.checked = f.reject;
                v.danger_on = f.reject;
                v.shortcut = k.reject.clone();
            }
        }
        Row::Unmark => {
            v.icon = 5;
            if f.plural {
                v.text = f.bulk_unmark_label.clone();
                v.bold = true;
                v.enabled = armed;
                v.shortcut = key_if(!rules.unmark_key_only_while_armed || armed, &k.unmark);
            } else {
                v.text = tr("Unmark");
                v.enabled = f.flag || f.reject;
                v.shortcut = k.unmark.clone();
            }
        }
        Row::DeleteSelected => {
            v.icon = 20;
            v.text = f.bulk_delete_label.clone();
            v.enabled = armed;
            v.shortcut = k.delete.clone();
        }
        Row::Undo => {
            v.icon = 6;
            // `cull-undo-label` is an English id; only its words are translated.
            v.text = if live.undo_label == "Undo move" { tr("Undo move") } else { tr("Undo last change") };
            v.enabled = live.undo;
            v.shortcut = k.undo.clone();
        }
        Row::Redo => {
            v.icon = 7;
            v.text = tr("Redo last change");
            v.enabled = live.redo;
            v.shortcut = k.redo.clone();
        }
        Row::Select => {
            v.icon = 8;
            v.text = if f.tile_selected { tr("Deselect") } else { tr("Select") };
            v.shortcut = k.select.clone();
            v.enabled = roll.map_or(gesture && f.idx >= 0, |r| r.choose);
        }
        Row::SelectAll => {
            v.icon = 9;
            v.text = tr("Select all");
            v.shortcut = k.select_all.clone();
            v.enabled = match roll {
                Some(r) => r.choose && !live.capture && (!rules.select_all_needs_rows || live.shown_rows > 0),
                None => gesture && !live.capture && if live.review_open && !live.immersive { live.review_rows > 0 } else { live.count_all > 0 },
            };
        }
        Row::ClearSelection => {
            v.icon = 10;
            v.text = f.clear_sel_label.clone();
            v.enabled = armed;
            v.shortcut = k.deselect.clone();
            v.bold = count > 0;
        }
        Row::SelectNew => {
            v.icon = 11;
            v.text = f.sel_new_label.clone();
            // Over the Library always: a press reads the export record of every folder the Library shows, in its full
            // view too (`roll_select_new.rs`). The open folder: its own record, not in Compare or immersive (the row's
            // handler refuses there).
            v.enabled = roll.is_some() || (f.has_manifest == Some(true) && !live.compare && !live.immersive);
        }
        Row::CompareA | Row::CompareB => {
            let a = row == Row::CompareA;
            v.icon = if a { 12 } else { 13 };
            v.text = if a { tr("Compare — send to A (left)") } else { tr("Compare — send to B (right)") };
            // The photo view's list, or over the Library its shown list, holds two photos.
            v.enabled = roll.map_or(live.count_all >= 2, |r| r.photos >= 2);
        }
        Row::CopyFinished | Row::CopyRaw | Row::CopyBoth => {
            let (icon, mode) = match row {
                Row::CopyFinished => (14, 0),
                Row::CopyRaw => (15, 1),
                _ => (16, 2),
            };
            v.icon = icon;
            v.shortcut = key_if(f.rank_mode == mode, &k.copy);
            if f.plural {
                v.bold = true;
                (v.text, v.enabled) = match row {
                    Row::CopyFinished => (f.bulk_copy_fin_label.clone(), f.bulk_copy_fin_on && armed),
                    Row::CopyRaw => (f.bulk_copy_raw_label.clone(), f.bulk_copy_raw_on && armed),
                    _ => (f.bulk_copy_both_label.clone(), f.bulk_copy_both_on && armed),
                };
            } else {
                (v.text, v.enabled) = match row {
                    Row::CopyFinished => (f.copy_fmt_label.clone(), f.has_finished),
                    Row::CopyRaw => (tr("Copy RAW"), f.has_raw),
                    _ => (tr("Copy both"), f.has_finished && f.has_raw),
                };
            }
        }
        Row::ZoomToFit => {
            v.icon = 22;
            v.text = tr("Zoom to fit");
            // Over the Library the row is greyed and a press does nothing (`Row::off_in_library`, the owner's order of
            // 13 December 2026); the photo view's as before.
            v.enabled = match roll {
                Some(_) => !row.off_in_library(),
                None => live.compare || !live.at_fit,
            };
            v.shortcut = k.zoom.clone();
        }
        Row::RotateRight | Row::RotateLeft => {
            let right = row == Row::RotateRight;
            v.icon = if right { 1 } else { 2 };
            v.shortcut = if right { k.rotcw.clone() } else { k.rotccw.clone() };
            if f.plural {
                v.text = if right { f.bulk_rot_cw_label.clone() } else { f.bulk_rot_ccw_label.clone() };
                v.bold = true;
                v.enabled = armed;
            } else {
                v.text = if right { tr("Rotate right") } else { tr("Rotate left") };
                v.enabled = !f.rotate_blocked;
            }
        }
        Row::InfoPanel => {
            v.icon = 23;
            v.text = live.info_title.clone();
            // Over the Library greyed, its full view too (`Row::off_in_library`; the owner, 13 December 2026: one rule
            // for the info panel in the Library, greyed there everywhere); the photo view's: lit, in its full screen too,
            // where the press leaves full screen and shows the panel (`view_rows::act`; question 9, answer B, "yes").
            v.enabled = !(roll.is_some() && row.off_in_library());
            v.shortcut = key_if(live.info_open && !live.immersive, &k.info);
        }
        Row::Immersive => {
            v.icon = 17;
            v.text = if live.immersive { tr("Exit immersive") } else { tr("Immersive (fullscreen)") };
            v.shortcut = k.full.clone();
        }
        Row::ViewExif => {
            v.icon = 18;
            v.text = tr("View EXIF");
            // The photo view: one photo's panel, dark on the counted menu. Over the Library the row opens the
            // right-clicked photo itself (`roll_menu.rs`, `open_for_row`), also when it is one of several chosen photos.
            v.enabled = !f.plural || roll.is_some();
        }
        Row::Reveal => {
            v.icon = 19;
            if f.plural {
                v.text = f.reveal_label.clone();
                v.bold = true;
                v.enabled = armed;
            } else {
                v.text = k.reveal_verb.clone();
            }
        }
        Row::DeleteThis => {
            v.icon = 20;
            v.text = if f.delete_asks { tr("Delete this photo…") } else { tr("Delete this photo") };
            v.shortcut = key_if(!f.plural, &k.delete);
        }
        Row::CopyPath => {
            // A path copy reads no file: offered over the open folder and the Library alike. The counted form copies
            // every chosen photo's path; its words stay "Copy path" (the board draws only these).
            v.icon = 27;
            v.text = tr("Copy path");
            v.enabled = !f.plural || armed; // a photo always has its JPG or its RAW
        }
        Row::OpenInPhotoView => {
            v.icon = 24;
            v.text = "Open in Photo View".into(); // not translated today (a plain literal, as the Library's words are until the language packs take them)
            v.enabled = !live.opening;
        }
    }
    v
}

/// Both mounts measure Select new / edited as shown. The Rating label sizes the menu only
/// while counted ("Rate 1234", MN6 B), in bold beyond its 42 px cell.
pub(crate) fn measure(_source: Source, facts: &MenuFacts) -> ui::MenuMeasure {
    ui::MenuMeasure { words: facts.rate_label.clone(), grows: facts.plural, select_new: facts.sel_new_label.clone() }
}

// ── A ROW'S SET-UP (tests and the picture lanes) ───────────────────────────────────────────────────────────────────

#[cfg(test)]
impl RollFacts {
    /// Nothing chosen, nothing to choose now, two photos shown.
    pub(crate) fn at_rest() -> RollFacts {
        RollFacts { armed: false, count: 0, uniform: -1, flag_sets: true, reject_sets: true, choose: false, photos: 2 }
    }
}

#[cfg(test)]
impl MenuFacts {
    /// The facts of a window no menu has been opened on (what its markup held before the facts left it): no photo, the
    /// rows' plain words, the open point at the window's anchors.
    pub(crate) fn at_rest(app: &MainWindow) -> MenuFacts {
        MenuFacts {
            idx: -1,
            target: -1,
            header: SharedString::new(),
            rating: 0,
            flag: false,
            reject: false,
            rotate_blocked: false,
            has_finished: false,
            has_raw: false,
            copy_fmt_label: tr("Copy image"),
            rank_mode: -1,
            delete_asks: true,
            tile_selected: false,
            plural: false,
            clear_sel_label: tr("Clear selection"),
            bulk_flag_label: tr("Flag"),
            bulk_reject_label: tr("Reject"),
            bulk_unmark_label: tr("Unmark"),
            bulk_copy_fin_label: tr("Copy image"),
            bulk_copy_raw_label: tr("Copy RAW"),
            bulk_copy_both_label: tr("Copy both"),
            bulk_copy_fin_on: false,
            bulk_copy_raw_on: false,
            bulk_copy_both_on: false,
            bulk_delete_label: tr("Delete…"),
            bulk_rot_cw_label: tr("Rotate right"),
            bulk_rot_ccw_label: tr("Rotate left"),
            reveal_label: tr("Reveal"),
            rate_label: tr("Rating"),
            has_manifest: Some(false),
            sel_new_label: tr("Select new / edited"),
            roll: None,
            point: (app.get_ctx_x(), app.get_ctx_y()),
        }
    }
}

/// A row's set-up: changes the facts the door keeps (a window at rest's when it keeps none) and hands them back to the
/// door as an open does, with the kept source (the photo menu's when none; the Library's when the facts carry the
/// roll's).
#[cfg(test)]
pub(crate) fn set_facts(app: &MainWindow, edit: impl FnOnce(&mut MenuFacts)) {
    let (review, mut facts) = match opened(app) {
        Some((source, kept)) => (source.review_menu(), kept),
        None => (false, MenuFacts::at_rest(app)),
    };
    edit(&mut facts);
    open(app, Source::of(review, facts.roll.is_some()), facts);
}

/// A row's set-up: opens the photo menu (`review` false) or the Review tile's menu as its site does: the facts the door
/// keeps (a window at rest's when none), the open point the window's
/// anchor for that menu holds (`ctx-x` / `ctx-y`, `sel-ctx-x` / `sel-ctx-y`), handed to the door as that menu's source;
/// then the menu's flag.
#[cfg(test)]
pub(crate) fn show(app: &MainWindow, review: bool) {
    let mut facts = facts(app);
    facts.point = if review { (app.get_sel_ctx_x(), app.get_sel_ctx_y()) } else { (app.get_ctx_x(), app.get_ctx_y()) };
    open(app, Source::of(review, facts.roll.is_some()), facts);
    if review { app.set_sel_ctx_open(true) } else { app.set_ctx_open(true) }
}

/// A row's set-up: opens the menu as [`show`] does, or closes it (its flag only, as a dismissal does).
#[cfg(test)]
pub(crate) fn set_open(app: &MainWindow, review: bool, open: bool) {
    match (open, review) {
        (true, _) => show(app, review),
        (false, true) => app.set_sel_ctx_open(false),
        (false, false) => app.set_ctx_open(false),
    }
}

/// The facts the door keeps (a window at rest's when it keeps none): what a test reads where it read a fact's window
/// property.
#[cfg(test)]
pub(crate) fn facts(app: &MainWindow) -> MenuFacts {
    opened(app).map_or_else(|| MenuFacts::at_rest(app), |(_, f)| f)
}

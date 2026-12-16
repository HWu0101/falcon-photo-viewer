//! THE PHOTO MENU, SAID ONCE IN RUST (the clean-up's step 1.6): the facts of an open photo menu ([`MenuFacts`]), the
//! rows and their order for each place the menu opens from ([`Source`], [`SourceRules`]), what each row shows and
//! whether it is available ([`view`], part (a)), what each row DOES ([`perform`], part (b)), and ONE component that
//! draws both menus from those rows (`ui/photo_menu.slint`, `PhotoMenu`, part (c)): the photo menu `ctxmenu` and the
//! Review tile's menu `sctxmenu` are its two mounts in `main_window.slint`. `photo_menu_tests.rs` proves, row for row,
//! that the menus draw what [`view`] says; `photo_menu_act_tests.rs` that every click and command does what it did
//! before part (b).
//!
//! - **The door** ([`open`]): the open folder's populate (`clipboard.rs`, `populate`, reached by `ctx-populate` from the
//!   four sites of the photo menu and by `review-menu-populate` from the Review tile in the photo view) and the
//!   Library's (`roll_menu.rs`, `RollView::menu_for`, reached by `roll-tile-menu` and `review-lib-menu`) each build ONE
//!   [`MenuFacts`] with a full struct literal (it has no `Default`, and product code builds it without `..`: a forgotten
//!   fact does not compile), with the open point its site handed over, and hand it here with its [`Source`]. The door
//!   keeps the facts and the source in [`State`] (the one place they are kept: no window property holds a fact),
//!   refills the row model with the rows the menu shows and steps `photo-menu-rev`.
//! - **The live terms** (`menu-live`, [`ui::MenuLive`]): what a row follows WHILE the menu is open (Undo and Redo, the
//!   counts, Compare, immersive, ...), bound once in the window, and `rev`, the door's count of opens.
//! - **The rows** (`photo-menu-rows`, [`MenuRowDef`](ui::MenuRowDef)): the open menu's rows in order, ONE model set in
//!   [`wire_view`] and refilled by the door; each mount of `PhotoMenu` repeats over it and draws a row by its kind.
//! - **The view** (`photo-menu-view(row, menu-live)`, answered by [`view`] with the open menu's source and facts from
//!   [`State`]): pure. WHY A PURE CALLBACK OVER THE LIVE TERMS: a binding `view(row, live)` is re-evaluated by Slint the
//!   moment any live term changes: no frame step, no lag at the slow tick rate, and a row's element is never re-created
//!   (Undo and Redo follow `can-cull-undo` with the menu open). `rev` makes it asked again after every open, since
//!   Slint cannot see the facts in [`State`]. `photo-menu-measure` ([`measure`]) answers the width rule the same way.
//! - **What a row does** ([`perform`]): every row's click in both menus (`photo-menu-act(row, arg)`, the row's number
//!   from its own data), every key and every Mac menu bar command (`menu-action(id, via-key)`, answered here: the id
//!   names its row once, [`COMMANDS`]) come here and read the open menu from the door's state ([`open_menu`]). The
//!   gates before a row are declared per row and side ([`WAYS`]), its availability is [`view`]'s, and ONE match
//!   ([`act`]) calls each row's handlers, in one order. Over the Library the roll's handlers act ([`LibraryRows`],
//!   which `roll_menu.rs` registers).
//!
//! WHERE THE CODE IS: what needs only the window (the facts, the rows, the door, the view, the wiring of the rows) is
//! `photo_menu_core.rs`, re-exported here (its header says why the cut is there: the picture lanes compile it); this
//! file adds what a row does and the app's wiring, and mounts the rows.
//!
//! WHERE [`State`] LIVES: on the window. [`wire_view`] sets `photo-menu-rows` to the [`State`] itself (it is the row
//! model, with the facts beside its rows, and the roll's handlers), so the door and [`perform`] are reached from the
//! window alone: the Library's populate and its handlers are wired without the window's shared state (`roll_menu::wire`),
//! and so are its rigs.
//!
//! Readable by others: [`open`], [`opened`], [`MenuFacts`], [`RollFacts`], [`Source`], [`Row`], [`rows`],
//! [`view`], [`perform`], [`Via`], [`COMMANDS`], [`LibraryRows`], [`library`].

#[path = "photo_menu_core.rs"]
mod core_parts;
pub(crate) use core_parts::*;

use std::rc::Rc;

use slint::{ComponentHandle, Model};

use crate::ui::{self, MainWindow};

/// Wires the door's state and the rows' two questions ([`wire_view`]), the rows' `photo-menu-act` and `menu-action`,
/// once, straight after `MainWindow::new()` where the app makes its window (beside `dialog_stack::wire`; the test rig's
/// `bare` does the same). A second call leaves the first's state (and the roll's handlers kept in it) as it is.
pub(crate) fn wire(app: &MainWindow) {
    if app.get_photo_menu_rows().as_any().downcast_ref::<State>().is_some() {
        return;
    }
    wire_view(app);
    // A row's click: the row acts, then the click closes its own menu (the mount's flag); a command that closes both
    // menus closes them here first, as `menu-action` did before the click's write.
    let aw = app.as_weak();
    app.on_photo_menu_act(move |row, arg| {
        let (Some(app), Some(row)) = (aw.upgrade(), Row::from_index(row)) else { return };
        if perform(&app, row, arg, Via::Click).closes() {
            close_both(&app);
        }
    });
    let aw = app.as_weak();
    app.on_menu_action(move |id, via_key| aw.upgrade().is_some_and(|app| command(&app, &id, via_key)));
}

// ── WHAT A ROW DOES: `perform`, the one place (the clean-up's step 1.6 (b)) ─────────────────────────────────────────

/// How a command reached the open menu (`menu-action`'s second argument): a row's own click, or a key. The Mac menu
/// bar's Photo commands arrive as keys (`frame_control::route_native_context_command`), as they did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Via {
    Click,
    Key,
}

/// What a row's action checks that the row's [`view`] does not: behaviour kept as it was before step 1.6 (b), each
/// the owner's to align with the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Recheck {
    None,
    /// Refused while a photo opens (`opening-photo`), though the row is drawn lit; the menu stays. The open folder's
    /// Delete and Copy rows (a delete or a copy waits for the whole folder), the Library's Delete rows and its Reveal.
    Opening,
}

/// HOW A CLICK OR A KEY REACHES A ROW'S HANDLER, on one side (the open folder or the Library): the gates before the
/// row's own check, in their order, who closes the menu, and the row's re-check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Way {
    /// The current-menu check first: a stale menu closes and nothing acts (the open folder's `context-stale`, the
    /// roll's own check over the Library, [`LibraryRows::stale`]).
    pub stale: bool,
    /// Then a dialog or a shortcut capture (`modal-open || capture-armed`): the command is taken, the menu stays.
    pub modal_capture: bool,
    /// The command closes BOTH menus once it acted or found the menu stale (the command path). Any other row closes
    /// only its own menu, by its click's own flag write.
    pub closes: bool,
    pub recheck: Recheck,
}

/// The command path: the rows a key or a Mac menu bar command can also reach (their ids are in [`COMMANDS`]).
const COMMAND: Way = Way { stale: true, modal_capture: true, closes: true, recheck: Recheck::None };
/// The same, refused while a photo opens.
const COMMAND_OPENING: Way = Way { recheck: Recheck::Opening, ..COMMAND };
/// A row over the Library that only its click reaches, done by the roll's handlers: the roll's gates; the click's own
/// flag write closes the menu.
const ROLL: Way = Way { stale: true, modal_capture: true, closes: false, recheck: Recheck::None };
/// The same, refused while a photo opens.
const ROLL_OPENING: Way = Way { recheck: Recheck::Opening, ..ROLL };
/// A row whose click calls its handler straight: no gate before the row; the handler keeps its own guards.
const STRAIGHT: Way = Way { stale: false, modal_capture: false, closes: false, recheck: Recheck::None };

/// THE GATES OF EVERY ROW, declared once, at the row's place in [`Row::ALL`]: `(the open folder, the Library)`.
const WAYS: [(Way, Way); 28] = [
    (STRAIGHT, STRAIGHT),                         // Header: `copy-ctx-name` (the menu stays)
    (STRAIGHT, STRAIGHT),                         // Separator: never clicked
    (COMMAND, COMMAND),                           // Rating
    (COMMAND, COMMAND),                           // Flag
    (COMMAND, COMMAND),                           // Reject
    (COMMAND, COMMAND),                           // Unmark
    (COMMAND_OPENING, COMMAND_OPENING),           // DeleteSelected
    (COMMAND, COMMAND),                           // Undo
    (COMMAND, COMMAND),                           // Redo
    (STRAIGHT, ROLL),                             // Select
    (STRAIGHT, STRAIGHT),                         // SelectAll
    (STRAIGHT, STRAIGHT),                         // ClearSelection
    (STRAIGHT, ROLL),                             // SelectNew
    (STRAIGHT, ROLL),                             // CompareA
    (STRAIGHT, ROLL),                             // CompareB
    (COMMAND_OPENING, COMMAND),                   // CopyFinished: the Library's copies read the roll's listing
    (COMMAND_OPENING, COMMAND),                   // CopyRaw
    (COMMAND_OPENING, COMMAND),                   // CopyBoth
    (STRAIGHT, ROLL),                             // ZoomToFit
    (COMMAND, COMMAND),                           // RotateRight
    (COMMAND, COMMAND),                           // RotateLeft
    (STRAIGHT, ROLL),                             // InfoPanel
    (STRAIGHT, ROLL),                             // Immersive
    (STRAIGHT, ROLL),                             // ViewExif
    (STRAIGHT, ROLL_OPENING),                     // Reveal
    (COMMAND_OPENING, COMMAND_OPENING),           // DeleteThis
    (STRAIGHT, ROLL),                             // OpenInPhotoView (the Library's Review tile's menu only)
    (STRAIGHT, ROLL),                             // CopyPath: `copy-shot-paths` over the open folder, the roll's paths
];

impl Row {
    /// The row's way on the side the menu is open on.
    pub(crate) fn way(self, library: bool) -> Way {
        let (folder, roll) = WAYS[self as usize];
        if library { roll } else { folder }
    }
}

// Every command id names a row whose way is the command path on both sides.
const _: () = {
    let mut i = 0;
    while i < COMMANDS.len() {
        let rows = COMMANDS[i].1.rows();
        assert!(!rows.is_empty(), "photo_menu::COMMANDS: a command names no row");
        let mut j = 0;
        while j < rows.len() {
            let (f, l) = WAYS[rows[j] as usize];
            assert!(f.stale && f.modal_capture && f.closes && l.stale && l.modal_capture && l.closes,
                "photo_menu::COMMANDS: a command's row is not on the command path");
            j += 1;
        }
        i += 1;
    }
};

/// What [`perform`] did, and whether its caller closes both menus now (`close`; else the menu stays, or the click's
/// own flag write closes it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Performed {
    /// The row's handler was called.
    Done { close: bool },
    /// A gate before the row refused it: the menu is stale (it closes where the row's way closes), or a dialog or a
    /// capture holds the window (it stays).
    Gated { close: bool },
    /// The row refused it: not available now ([`view`]), or its re-check ([`Recheck`]); the menu stays.
    Refused,
    /// No menu is open.
    NoMenu,
}

impl Performed {
    /// The caller closes both menus now.
    pub(crate) fn closes(self) -> bool {
        matches!(self, Performed::Done { close: true } | Performed::Gated { close: true })
    }
}

/// A command id's row: one row with its argument, or the row that wears a key in the open menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Row(Row, i32),
    Wears(Key),
}

/// A key whose row depends on the open menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    /// The delete key: "Delete N photos…" in a counted menu, "Delete this photo" in a single one (the row that shows it).
    Delete,
    /// The copy key: the copy row first in the person's order of copies (`ctx-rank-mode`), or none.
    Copy,
}

impl Command {
    /// Every row the command can name (the const check above reads them).
    const fn rows(self) -> &'static [Row] {
        match self {
            Command::Row(Row::Rating, _) => &[Row::Rating],
            Command::Row(Row::Flag, _) => &[Row::Flag],
            Command::Row(Row::Reject, _) => &[Row::Reject],
            Command::Row(Row::Unmark, _) => &[Row::Unmark],
            Command::Row(Row::DeleteThis, _) => &[Row::DeleteThis],
            Command::Row(Row::RotateRight, _) => &[Row::RotateRight],
            Command::Row(Row::RotateLeft, _) => &[Row::RotateLeft],
            Command::Row(Row::CopyFinished, _) => &[Row::CopyFinished],
            Command::Row(Row::CopyRaw, _) => &[Row::CopyRaw],
            Command::Row(Row::CopyBoth, _) => &[Row::CopyBoth],
            Command::Row(Row::Undo, _) => &[Row::Undo],
            Command::Row(Row::Redo, _) => &[Row::Redo],
            Command::Row(..) => &[],
            Command::Wears(Key::Delete) => &[Row::DeleteSelected, Row::DeleteThis],
            Command::Wears(Key::Copy) => &[Row::CopyFinished, Row::CopyRaw, Row::CopyBoth],
        }
    }

    /// The row the command acts on in the open menu, with its argument (`None`: the copy key with no copy first).
    fn resolve(self, facts: &MenuFacts) -> Option<(Row, i32)> {
        match self {
            Command::Row(row, arg) => Some((row, arg)),
            Command::Wears(Key::Delete) => Some((if facts.plural { Row::DeleteSelected } else { Row::DeleteThis }, 0)),
            Command::Wears(Key::Copy) => match facts.rank_mode {
                0 => Some((Row::CopyFinished, 0)),
                1 => Some((Row::CopyRaw, 0)),
                2 => Some((Row::CopyBoth, 0)),
                _ => None,
            },
        }
    }
}

/// THE COMMAND IDS, the one table (`menu-action`'s first argument: the keys pass their key map names, the Mac menu bar
/// its command's id from here, `menubar_model::context_action`).
pub(crate) const COMMANDS: [(&str, Command); 19] = [
    ("flag", Command::Row(Row::Flag, 0)),
    ("reject", Command::Row(Row::Reject, 0)),
    ("unflag", Command::Row(Row::Unmark, 0)),
    ("delete", Command::Wears(Key::Delete)),
    ("delete-one", Command::Row(Row::DeleteThis, 0)),
    ("rotcw", Command::Row(Row::RotateRight, 0)),
    ("rotccw", Command::Row(Row::RotateLeft, 0)),
    ("copy", Command::Wears(Key::Copy)),
    ("copy-fin", Command::Row(Row::CopyFinished, 0)),
    ("copy-raw", Command::Row(Row::CopyRaw, 0)),
    ("copy-both", Command::Row(Row::CopyBoth, 0)),
    ("rate0", Command::Row(Row::Rating, 0)),
    ("rate1", Command::Row(Row::Rating, 1)),
    ("rate2", Command::Row(Row::Rating, 2)),
    ("rate3", Command::Row(Row::Rating, 3)),
    ("rate4", Command::Row(Row::Rating, 4)),
    ("rate5", Command::Row(Row::Rating, 5)),
    ("undo", Command::Row(Row::Undo, 0)),
    ("redo", Command::Row(Row::Redo, 0)),
];

/// The command an id names, if it is one of the menu's.
pub(crate) fn command_of(id: &str) -> Option<Command> {
    COMMANDS.iter().find(|(i, _)| *i == id).map(|(_, c)| *c)
}

/// The id of a command (the Mac menu bar's commands are named from here).
pub(crate) fn id_of(command: Command) -> Option<&'static str> {
    COMMANDS.iter().find(|(_, c)| *c == command).map(|(i, _)| *i)
}

/// THE OPEN MENU AS THE CLICK READS IT: the source and the facts the door keeps ([`State`], the menu the rows draw),
/// while that menu is open (its own flag: `sel-ctx-open` for the Review tile's menu, `ctx-open` for the photo menu).
/// The one function every row's action, every key and every Mac menu bar command reads the open menu through.
pub(crate) fn open_menu(app: &MainWindow) -> Option<(Source, MenuFacts)> {
    let (source, facts) = opened(app)?;
    let open = if source.review_menu() { app.get_sel_ctx_open() } else { app.get_ctx_open() };
    open.then_some((source, facts))
}

/// THE LIBRARY'S HANDLERS of the rows it does (`roll_menu.rs` registers them once, where the roll is wired, through
/// [`library`]): each acts on the photo or the selection the roll's menu was opened on, with the roll's own guards.
pub(crate) trait LibraryRows {
    /// The roll's half of the current-menu check (`roll-menu-stale`, the same function).
    fn stale(&self, app: &MainWindow) -> bool;
    /// One photo's mark or rating, toggled from the marks the menu shows (the roll's single entry).
    fn mark(&self, app: &MainWindow, ask: crate::roll_view::MarkAsk, clear: bool);
    /// The selection's mark or rating (the keys' group entry: one action, one Undo, the counted sentences).
    fn group_mark(&self, app: &MainWindow, ask: crate::roll_view::MarkAsk, clear: bool, via: crate::support::BulkArmSource);
    /// A Rotate row: the menu's photo, or the selection on a counted row (`plural`), by `quarter_turns` (positive is
    /// clockwise), through the keys' entry (`roll_turns.rs`: one action, one Undo, the photo view's words).
    fn turn(&self, app: &MainWindow, quarter_turns: i32, plural: bool);
    /// Select / Deselect: the captured photo's Ctrl-click toggle.
    fn toggle(&self, app: &MainWindow);
    /// Select all (the roll's, asked as the menu's site: a panel tile's menu works on Months and Years, the owner's 4B).
    fn select_all(&self, app: &MainWindow);
    /// Clear selection (the same, with its Restore pill).
    fn clear_selection(&self, app: &MainWindow);
    /// "Open in Photo View".
    fn open_in_photo_view(&self, app: &MainWindow);
    /// "Compare — send to A (left)" (`half` 0) or "… to B (right)" (1): the menu's photo opens in the photo view's A/B
    /// compare, in that half.
    fn compare(&self, app: &MainWindow, half: i32);
    /// Reveal: the photo's file, or the selection's files of one folder.
    fn reveal(&self, app: &MainWindow, plural: bool);
    /// A row of the view of one photo (Zoom to fit, the info panel row, Immersive, View EXIF): the menu's photo opens in
    /// the photo view, as a click on its tile, and the row is done there once it has landed (`roll_open::open_for_row`).
    fn open_for_row(&self, app: &MainWindow, row: crate::view_rows::ViewRow);
    /// A Delete row: the menu's photo, or the selection on the counted row (`plural`), is asked about by the Library's
    /// delete question (`library_file_ops.rs`), over every folder the photos lie in.
    fn delete(&self, app: &MainWindow, plural: bool);
    /// "Copy path": the menu's photo's path, or the selection's paths on the counted row (`plural`), through the path
    /// copy's one body (`copy-paths`).
    fn copy_path(&self, app: &MainWindow, plural: bool);
    /// A Copy row (`kind`: 0 the finished image, 1 the RAW, 2 both): the menu's photo's files, or on the counted row
    /// (`plural`) the selection's, through the photo view's copy (`clipboard::do_copy_kind`, `do_copy_kind_bulk`).
    fn copy(&self, app: &MainWindow, kind: i32, plural: bool);
    /// "Select new / edited": the photos of every folder the Library shows that are new or edited since Falcon exported
    /// them become the chosen photos, once their folders' records are read (`roll_select_new.rs`).
    fn select_new(&self, app: &MainWindow);
}

/// Where no roll answers: the open folder's side (no row there asks the roll: each arm of [`act`] that does is the
/// Library's) and a window whose roll is not wired (`run` refused every row that would ask it).
struct NoRoll;

impl LibraryRows for NoRoll {
    fn stale(&self, _: &MainWindow) -> bool {
        false
    }
    fn mark(&self, _: &MainWindow, _: crate::roll_view::MarkAsk, _: bool) {}
    fn group_mark(&self, _: &MainWindow, _: crate::roll_view::MarkAsk, _: bool, _: crate::support::BulkArmSource) {}
    fn turn(&self, _: &MainWindow, _: i32, _: bool) {}
    fn toggle(&self, _: &MainWindow) {}
    fn select_all(&self, _: &MainWindow) {}
    fn clear_selection(&self, _: &MainWindow) {}
    fn open_in_photo_view(&self, _: &MainWindow) {}
    fn compare(&self, _: &MainWindow, _: i32) {}
    fn reveal(&self, _: &MainWindow, _: bool) {}
    fn open_for_row(&self, _: &MainWindow, _: crate::view_rows::ViewRow) {}
    fn delete(&self, _: &MainWindow, _: bool) {}
    fn copy_path(&self, _: &MainWindow, _: bool) {}
    fn copy(&self, _: &MainWindow, _: i32, _: bool) {}
    fn select_new(&self, _: &MainWindow) {}
}

/// The roll's handlers, kept with the door's state (none on a window [`wire`] never ran on).
pub(crate) fn library(app: &MainWindow, rows: Rc<dyn LibraryRows>) {
    keep_handlers(app, Rc::new(rows));
}

fn library_rows(app: &MainWindow) -> Option<Rc<dyn LibraryRows>> {
    handlers(app).and_then(|h| h.downcast::<Rc<dyn LibraryRows>>().ok()).map(|rows| (*rows).clone())
}

/// THE ONE PLACE A ROW OF EITHER MENU ACTS, for a click, a key or a Mac menu bar command (`arg`: the stars for the
/// rating row, else 0). Reads the open menu ([`open_menu`]: the door's state) and the live terms (`menu-live`, the one
/// property the rows bind), then:
/// - a. the gates the row's way has ([`Row::way`], declared in [`WAYS`]), in their order: the current-menu check (a
///   stale menu closes, nothing acts), then a dialog or a capture (taken, the menu stays);
/// - b. the row's availability as [`view`] says it, IN PLACE of the checks each path repeated, and the row's declared
///   re-check ([`Recheck`]);
/// - c. the row: [`act`] calls its handlers with its targets; each handler keeps its own guards.
pub(crate) fn perform(app: &MainWindow, row: Row, arg: i32, via: Via) -> Performed {
    let Some((source, facts)) = open_menu(app) else { return Performed::NoMenu };
    run(app, source, &facts, Some((row, arg)), row.way(source.library()), via)
}

/// [`perform`] on the menu already read; `None` for a command whose key no row wears (the gates still apply, then it
/// is refused).
fn run(app: &MainWindow, source: Source, facts: &MenuFacts, row: Option<(Row, i32)>, way: Way, via: Via) -> Performed {
    let lib = if source.library() { library_rows(app) } else { None };
    // Over the Library the rows with gates are the roll's; on a window whose roll is not wired nothing answers them
    // and the menu stays.
    if source.library() && way.stale && lib.is_none() {
        return Performed::Refused;
    }
    let live = app.get_menu_live();
    // a. The gates: the current-menu check here, then the rest with b ([`admitted`]).
    if way.stale && lib.as_ref().map_or_else(|| app.invoke_context_stale(), |l| l.stale(app)) {
        return Performed::Gated { close: way.closes };
    }
    match admitted(source, facts, row, way, &live) {
        // c. The row.
        Ok((row, arg)) => {
            act(app, row, arg, via, source, facts, &live, lib.as_deref());
            Performed::Done { close: way.closes }
        }
        Err(refused) => refused,
    }
}

/// [`run`]'s gates after the current-menu check, and b: a dialog or a capture (the command is taken, the menu stays),
/// then the row's availability as [`view`] draws it and its declared re-check. `Ok`: the row and its argument act.
fn admitted(source: Source, facts: &MenuFacts, row: Option<(Row, i32)>, way: Way, live: &ui::MenuLive) -> Result<(Row, i32), Performed> {
    if way.modal_capture && (live.modal || live.capture) {
        return Err(Performed::Gated { close: false });
    }
    // b. The row's own availability, as drawn, and its re-check.
    let Some((row, arg)) = row else { return Err(Performed::Refused) };
    let v = view(row, source, facts, live);
    let rechecked = match way.recheck {
        Recheck::None => false,
        Recheck::Opening => live.opening,
    };
    if !v.shown || !v.enabled || rechecked {
        return Err(Performed::Refused);
    }
    Ok((row, arg))
}

/// WHETHER `menu-action(id)` WOULD ACT NOW on the open menu read as `source` and `facts` (the Mac's menu bar enables a
/// row the open menu takes by this, `roll_view::menu_bar_target`): the same steps as a command ([`command`], [`run`]),
/// the action left out, and its current-menu check too, which can change the Library's choice and which the window's
/// timer answers each tick by closing a menu that is no longer current (`clipboard::close_stale_context_menus`).
/// `None`: the id names none of the menu's commands (the caller's own arm runs).
#[cfg_attr(not(any(target_os = "macos", test)), expect(dead_code, reason = "only the macOS menu bar's reading asks it"))]
pub(crate) fn command_acts(app: &MainWindow, source: Source, facts: &MenuFacts, live: &ui::MenuLive, id: &str) -> Option<bool> {
    let command = command_of(id)?;
    let way = command.rows()[0].way(source.library());
    if source.library() && way.stale && library_rows(app).is_none() {
        return Some(false);
    }
    Some(admitted(source, facts, command.resolve(facts), way, live).is_ok())
}

/// `menu-action(id, via-key)`: the keys', the Mac menu bar's (and a row's, by its id) way into the open menu. False
/// when no menu is open or the id is none of the menu's (the caller's own arm runs); else true, the command taken (a
/// key marks itself used so a held key does not repeat onto the photo once the menu closes).
fn command(app: &MainWindow, id: &str, via_key: bool) -> bool {
    if !app.get_ctx_open() && !app.get_sel_ctx_open() {
        return false;
    }
    let Some(command) = command_of(id) else { return false };
    if via_key {
        app.set_menu_key_used(true);
    }
    let via = if via_key { Via::Key } else { Via::Click };
    let done = match open_menu(app) {
        Some((source, facts)) => {
            let row = command.resolve(&facts);
            // The way of the rows the command names: the command path on both sides (the const check on `COMMANDS`).
            let way = command.rows()[0].way(source.library());
            run(app, source, &facts, row, way, via)
        }
        None => Performed::NoMenu,
    };
    if done.closes() {
        close_both(app);
    }
    true
}

fn close_both(app: &MainWindow) {
    app.set_ctx_open(false);
    app.set_sel_ctx_open(false);
}

/// The point the menu opened at, in window coordinates (View EXIF pins its panel there), from the point its site handed
/// the door ([`MenuFacts::point`]): the photo menu's sites hand it in the content's coordinates (the content's top is
/// added now, as the row always added it), the Review tile's in the window's.
pub(crate) fn open_point(app: &MainWindow, source: Source, facts: &MenuFacts) -> (f32, f32) {
    let (x, y) = facts.point;
    if source.review_menu() { (x, y) } else { (x, y + app.get_content_top()) }
}

/// c. WHAT EACH ROW DOES, on the open folder and over the Library: its handlers and its targets.
/// The open folder's single rows act on the photo the menu was opened on ([`MenuFacts::idx`]); View EXIF and Reveal
/// on the site's own target where the source says so ([`SourceRules::site_target`]); the counted rows on the
/// selection. Over the Library the roll's handlers ([`LibraryRows`]) act on what the roll's menu captured.
fn act(app: &MainWindow, row: Row, arg: i32, via: Via, source: Source, f: &MenuFacts, live: &ui::MenuLive,
    lib: Option<&dyn LibraryRows>) {
    use crate::roll_view::MarkAsk;
    use crate::support::BulkArmSource;
    use crate::view_rows::ViewRow;
    let rules = source.rules();
    let rate_armed = rate_armed(f, live);
    let site = if rules.site_target { f.target } else { f.idx };
    let mark_ask = |row: Row| match row {
        Row::Flag => MarkAsk::Flag,
        Row::Reject => MarkAsk::Reject,
        _ => MarkAsk::Unmark,
    };
    // The Library's handlers, present for every row that asks them (`run` refused such a row otherwise).
    let roll = lib.unwrap_or(&NoRoll);
    match (row, source.library()) {
        (Row::Header, _) => app.invoke_copy_ctx_name(),
        (Row::Separator, _) => {}
        (Row::Rating, false) => {
            if rate_armed {
                if via == Via::Key { app.invoke_bulk_rate_ask_key(arg) } else { app.invoke_bulk_rate_ask(arg) }
            } else {
                // A star of the row clears the rating it shows; a key, as the person's setting says.
                let clear = arg > 0 && f.rating == arg && (via == Via::Click || app.get_same_key_clear());
                app.invoke_sel_set_rating(f.idx, if clear { 0 } else { arg }, true);
            }
        }
        (Row::Rating, true) => {
            let ask = MarkAsk::Rate(arg);
            let clear = via == Via::Click || app.get_same_key_clear();
            if rate_armed {
                roll.group_mark(app, ask, clear, if via == Via::Key { BulkArmSource::Keys } else { BulkArmSource::Actions });
            } else {
                roll.mark(app, ask, clear);
            }
        }
        (Row::Flag | Row::Reject | Row::Unmark, false) => {
            if f.plural {
                app.invoke_bulk_mark(match row { Row::Flag => 0, Row::Reject => 1, _ => 2 });
            } else {
                match row {
                    Row::Flag => app.invoke_sel_toggle_flag(f.idx, true),
                    Row::Reject => app.invoke_sel_toggle_reject(f.idx, true),
                    _ => app.invoke_sel_unmark(f.idx, true),
                }
            }
        }
        (Row::Flag | Row::Reject | Row::Unmark, true) => {
            // The roll's marks follow the person's re-press setting from a row too, and its group entry is the keys'.
            if f.plural {
                roll.group_mark(app, mark_ask(row), app.get_same_key_clear(), BulkArmSource::Keys);
            } else {
                roll.mark(app, mark_ask(row), app.get_same_key_clear());
            }
        }
        (Row::DeleteSelected, false) => app.invoke_bulk_delete_ask(),
        (Row::DeleteThis, false) => app.invoke_delete_shot(f.idx),
        (Row::Undo, _) => app.invoke_undo(),
        (Row::Redo, _) => app.invoke_redo(),
        (Row::Select, false) => app.invoke_sel_gesture(f.idx, 0, rules.select_from_panel),
        (Row::Select, true) => roll.toggle(app),
        (Row::SelectAll, false) => app.invoke_select_all_displayed(),
        (Row::SelectAll, true) => roll.select_all(app),
        (Row::ClearSelection, false) => app.invoke_clear_selection(),
        (Row::ClearSelection, true) => roll.clear_selection(app),
        (Row::SelectNew, false) => app.invoke_select_new_edited(),
        (Row::SelectNew, true) => roll.select_new(app),
        (Row::CompareA, false) => app.invoke_sel_to_compare(f.idx, 0),
        (Row::CompareB, false) => app.invoke_sel_to_compare(f.idx, 1),
        (Row::CompareA, true) => roll.compare(app, 0),
        (Row::CompareB, true) => roll.compare(app, 1),
        (Row::CopyFinished | Row::CopyRaw | Row::CopyBoth, false) => {
            let mode = match row { Row::CopyFinished => 0, Row::CopyRaw => 1, _ => 2 };
            if f.plural { app.invoke_copy_selected(mode) } else { app.invoke_copy_files(f.idx, mode) }
        }
        (Row::ZoomToFit, false) => app.invoke_pan_reset(),
        // Over the Library the rows of the view of one photo open the menu's photo and are done on it there. Zoom to fit
        // and the info panel row are greyed there (`ViewRow::off_in_library`), so `admitted` refuses their press first.
        (Row::ZoomToFit, true) => roll.open_for_row(app, ViewRow::ZoomFit),
        (Row::RotateRight | Row::RotateLeft, false) => {
            let turns = if row == Row::RotateRight { 1 } else { -1 };
            if f.plural { app.invoke_bulk_rotate(turns) } else { app.invoke_rotate_shot(f.idx, turns) }
        }
        (Row::RotateRight | Row::RotateLeft, true) => roll.turn(app, if row == Row::RotateRight { 1 } else { -1 }, f.plural),
        // In Falcon's full screen the info panel row leaves it and shows the panel (`view_rows::act`, the Mac's View menu
        // row's body); out of it the panel's switch, as always.
        (Row::InfoPanel, false) if live.immersive => crate::view_rows::act(app, ViewRow::Info, -1),
        (Row::InfoPanel, false) => app.invoke_toggle_info_panel(),
        (Row::InfoPanel, true) => roll.open_for_row(app, ViewRow::Info),
        (Row::Immersive, false) => app.invoke_toggle_fullscreen(),
        // "Exit immersive" over the Library's full screen leaves it and nothing else, as F does there: the Library stays
        // where it was and no photo opens (the owner, 13 December 2026, question 10: "leaving full screen is simply
        // leaving full screen, nobody asked for changing the view"). Out of full screen the row opens the menu's photo
        // and enters full screen there.
        (Row::Immersive, true) if live.immersive => app.invoke_toggle_fullscreen(),
        (Row::Immersive, true) => roll.open_for_row(app, ViewRow::Immersive),
        (Row::ViewExif, false) => {
            let (x, y) = open_point(app, source, f);
            app.invoke_float_exif_open(site, x, y);
        }
        // The panel placed for the right press's point of the window, as the photo view's row places it.
        (Row::ViewExif, true) => {
            let (x, y) = open_point(app, source, f);
            roll.open_for_row(app, ViewRow::Exif { x, y });
        }
        (Row::Reveal, false) => {
            if f.plural { app.invoke_reveal_selected() } else { app.invoke_reveal_shot(site) }
        }
        (Row::Reveal, true) => roll.reveal(app, f.plural),
        (Row::OpenInPhotoView, true) => roll.open_in_photo_view(app),
        // The photo the menu was opened on (not the photo shown), or the selection on the counted row.
        (Row::CopyPath, false) => app.invoke_copy_shot_paths(f.idx, f.plural),
        (Row::CopyPath, true) => roll.copy_path(app, f.plural),
        // Not in the open folder's menus (`SourceRules::open_in_photo_view`): `view` hides it, so never reached.
        (Row::OpenInPhotoView, false) => {}
        (Row::DeleteSelected | Row::DeleteThis, true) => roll.delete(app, row == Row::DeleteSelected),
        (Row::CopyFinished | Row::CopyRaw | Row::CopyBoth, true) => {
            roll.copy(app, match row { Row::CopyFinished => 0, Row::CopyRaw => 1, _ => 2 }, f.plural);
        }
    }
}

#[cfg(test)]
#[path = "photo_menu_tests.rs"]
pub(crate) mod tests;

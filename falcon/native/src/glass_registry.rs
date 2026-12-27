//! THE GLASS REGISTRY (the clean-up's steps 1.2 and 1.3, 23 November 2026): every place in the markup that hosts a surface of the
//! real backdrop's glass (`glass_backdrop.rs`) has ONE id here ([`GlassId`]), and ONE table ([`TABLE`]) says, in paint
//! order, what each host is: its `Surface`, when it is mounted, which look draws its glass, its corner, its look under the
//! pointer and what it shows without its glass. EVERY host of that glass is a row (the clean-up's step 1.3 (d)): the scene
//! (`glass_trial::d_scene`) is the table's walk, and the one other surface of the frame is the title bar's grouped glass
//! (`Surface::ShapeRow`, its pieces in `TbGlass` (`glass_trial::TB_SLOTS`), added after the scene).
//!
//! HOW A HOST TAKES PART (ui/structs.slint, `GlassIds` and `GlassReg`; ui/panels.slint, `GlassSpot` and `GlassPicture`):
//! - It mounts `GlassSpot { id: GlassIds.<name>; }` as a child at 0, 0 of its surface, filling it (or, where the surface's
//!   element takes no child, as a sibling laid over it at its place: the jump list's card, the floating EXIF panels; on a
//!   shell, `MenuPanel`, `ModalHost`, `CornerStub`, `ReviewPanel`, the host names only its `glass-id` and the shell holds
//!   the spot). A host repeated by a `for` takes one id a row (`GlassIds.<first> + <row>`). The spot pushes the
//!   surface's rectangle (window logical px, from its own `absolute-position`, wherever the surface lies: on the stage,
//!   in a panel, in the window) and its hover amount (`hover:`, for a row whose look under the pointer is pushed) into
//!   `GlassReg.reports[id]` from its `init` and `changed` handlers (its id's change and the lists' making, [`init`],
//!   included), which Slint runs before every render, so this module
//!   reads this frame's rectangle in `BeforeRendering`. Its `fits` is a BINDING on that very rectangle and
//!   `GlassReg.slots[id]`, so it follows Rust's slot write in the same frame; the surface's `glass:` is its look gate and
//!   the spot's `fits`.
//! - It mounts `GlassPicture { id: GlassIds.<name>; }` just under the surface, outside its clip and its fading layer: the
//!   tile `GlassReg.slots[id]` names in `GlassReg.canvas`.
//! - Here, its row of [`TABLE`]. In `BeforeRendering` the scene takes the table's surfaces ([`spots`]) and [`write_slots`]
//!   writes each row's slot, a row only where it differs from what is there.
//!
//! ONE HOST A SLOT, NEVER TWO: an id is a HOST, not a surface (the colour space's note has two hosts: two ids of one
//! `Surface`). A host that leaves runs no code, and when two hosts change places in one frame the one that leaves can
//! still push after the one that comes has pushed its first rectangle; with an id of its own that late push lands in its
//! own row, which its mount condition then hides. (The title bar's pieces met this, 22 November 2026; the owner: "the top
//! bar filmstrip/grid/library gets connected once went back from library view".)
//!
//! LIVENESS, once, here: a row whose mount condition is false or whose reported rectangle is empty is absent. A stale
//! report never shows: the slot is planned for this frame's report, and `fits` compares it with the rectangle the host
//! has now.
//!
//! WHAT A ROW CARRIES: its surface, or the surface its host's view picks ([`Pick`]); its look gate ([`Gate`]); its corner
//! ([`Radius`]); its look under the pointer ([`Hover`]: none, held, or its host's pushed amount); its look without its
//! glass ([`Fallback`]); its `BigGlass` flag; and what its spot carries beyond its shape ([`Row::extra`]: a darker patch
//! under buttons, the light under an armed row, a hole). The extras' corners and levels are the planner's
//! (`glass_trial::d_surface`), so this module stays free of the glass crate.
//!
//! THE PHOTO-FED ENGINE'S HOSTS REPORT HERE TOO (step 1.3, job C): its seven panels (`glass_trial::PANELS`) are planned
//! from the photo's own texture into their own canvas, with their own slots (the window's `glass-info` and the rest); only
//! their reports come through the registry. Three of its hosts are also hosts of the real backdrop's glass (the opened
//! info panel, its "i" stub, the right pill): each reports ONCE, in its row, for both engines. Its four other hosts (the
//! develop panel, its magnifier stub, the full-screen cull card, the left pill) have no table row: each is a [`SceneHost`],
//! a reporter alone, whose row in `GlassReg.reports` follows the table's.
//!
//! Compiled into `falcon-native` and, through `#[path]`, into `platform-tests/stage_look.rs` (as `dialog_stack.rs`), so it
//! uses only `falcon_ui` and Slint.
//!
//! A NEW SURFACE: its `Surface` member below (and its name arm in `glass_backdrop.rs`, `Surface::name`); ONE `GlassId`
//! member and ONE row of [`TABLE`], each at its place in the paint order; ONE `GlassIds` constant in ui/structs.slint with
//! the same number; in the host, its `GlassSpot` and its `GlassPicture`. A mount condition that is an expression is ONE
//! named root property, which the host's `if` reads too.

use std::cell::{Cell, OnceCell};

use falcon_ui as ui;
use slint::{ComponentHandle, Model};

/// A surface that takes the real backdrop's glass: a row of this table (`glass_trial::d_scene`), the title bar's grouped
/// shape row, or the soft edge's bands. Its glass, rim and kind: `glass_backdrop.rs` (`Surface::material`, `thin`, `kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Surface {
    /// "View EXIF": up to four at once. A medium panel that keeps its dark glass (see `glass_backdrop::Kind`).
    FloatExif(u8),
    PhotoMenu,
    TileMenu,
    SortMenu,
    LanguageList,
    CompareBar,
    CompareA,
    CompareB,
    /// The notification toast (the owner, 12 November 19:33: "Also use menu's glass for the
    /// notification toast"): the menu's material with the pills' THIN 6 rim. It slides and fades in.
    Toast,
    /// Lane G, G1: the opened info panel in its FULL view (the owner, 13 November: "the full exif panel is
    /// still opaque while the floating exif panel from context menu has the right dark glass"): the floating
    /// EXIF panels' material (the menu's) with the panels' 11 px rim. Without its glass it is today's solid
    /// surface.
    InfoFull,
    /// Lane G, G2: in A/B Compare (where the scene model, which reads ONE photo, is blocked) the scene
    /// model's panels mounted there take their glass from the real backdrop, each with its normal view's
    /// look: the opened info panel in its Standard or Simple view (the panels' own glass and 11 px rim, its
    /// backings under Flag and Reject), the "i" stub (Today's layout) and the right pill (the pills' THIN 6).
    Info,
    InfoStub,
    RightPill,
    /// Lane G, G4 (the owner, 13 November: "the big panels like settings, review, notifications ... should
    /// have the same material as the hovered state of the exif panel"): Settings, the Review panel and the
    /// notifications panel, in the floating EXIF panels' material with the panels' 11 px rim, their hover
    /// amount held at 1 (so they wear the row "Under the pointer"'s look at rest). Without their glass they
    /// are today's solid panels.
    Settings,
    Review,
    Events,
    /// Stage 6: the Folders panel ("the folder panel count as a big panel like any other ones opens from the top bar",
    /// 18 November 2026), as the three above; its tree's block is its one K2b block.
    FoldersPanel,
    /// Lane H (the owner, 13 November: "speed panel, the background rectangle in the jump menu"): the
    /// browsing-speed popup, the card of Settings' section list and the card of the Review panel's jump
    /// list, in the big panels' glass (hover held at 1; without their glass today's solid surfaces).
    Speed,
    Sections,
    Jump,
    RollJump,
    /// The title bar's folder row (29 November 2026): its menu (the folders beside the open folder and the row's
    /// actions) and the list behind its "…" (the folders that left the row), menus as the Sort menu is.
    RowMenu,
    RowList,
    /// Lane H, H5 (the owner, 13 November: "Apply to hover preview too"): the Review panel's hover preview,
    /// its frame (the 6 px rim round the enlarged photo) in the big panels' glass. The photo box it frames
    /// is opaque and covers the rest, so it is drawn with that box as its hole (`glass_backdrop::DSurface::hole`).
    Preview,
    /// A4 (LB8 A, the owner, 15 November 2026: a tooltip is "Glass, like the corner pills."): the tooltip (`tiplayer`),
    /// the window's last surface, in the pills' material with their thin rim and their shadow, at its own corner
    /// (`Theme.radius-sm`). Without its glass it is today's dark tooltip.
    Tip,
    /// A7 (P5 B, the owner's pick: "the tooltips' glass"): the colour space's note, above the develop panel or the
    /// left pill, or above the full-screen line's row (one shows at a time), in the tooltips' glass at its own corner
    /// (`Theme.radius-sm`). Without its glass it is today's dark note.
    Note,
    /// A7 (P5 B): the preload meter's own tooltip (its text changes while it shows), in the tooltips' glass. Without
    /// its glass it is today's dark tooltip.
    MeterTip,
    /// A8 (16 November 2026; S1, the owner's pick "A3; S1"): THE DIALOGS, each a big panel ("the earlier decided ones
    /// that uses that Q7-G/K2b material all count towards big panels"): the file-operation confirmation, the
    /// unapplied-rotations reminder, the export sheet (with the watermark editor), the welcome panel, the "open with
    /// Falcon" prompt, the update prompt, the font picker, the delete-preset and the forget-display confirmations, About.
    /// Without their glass, today's solid sheets.
    Confirm,
    RotReminder,
    Export,
    Welcome,
    AssocPrompt,
    UpdatePrompt,
    FontPicker,
    PresetDel,
    DisplayDel,
    About,
    ZoomControls,
    ZoomNavigator,
    /// LGLASS (25 November 2026): THE LIBRARY'S SURFACES OVER THE MOVING ROLL, in roll.slint: the floating heading
    /// (`floathead`), the reading line (`dateline`), the note "Putting the dates in order…" (`datenote`) and the bottom
    /// bar (`bottombar`); and, in a narrow window, the upper bar (`levelsbar`, [`GlassId::LibraryLevels`]). The owner's bar (15 November 2026): clear glass "as the corner pills"; asked whether the floating
    /// heading and the note take the same glass in this job, the owner answered "B" (all of them, 25 November 2026); the
    /// reading line is drawn as the floating heading's kind "value for value", so it takes it too ("Consistency! all
    /// elements of the same type should follow the same set of patterns.", 19 November 2026). Each a small panel (the
    /// corner pills' glass and thin rim) at its own corner. Without its glass, today's solid surface. Its darkness eases
    /// (the owner, 15 November 2026: "It eases: it darkens quickly and clears slowly."; `glass_backdrop::ease`).
    LibraryHeading,
    LibraryLine,
    LibraryNote,
    LibraryBar,
    /// The upper bar of a narrow window (30 November 2026; the owner's LB51 and LB52): the bar with the date levels
    /// alone, 8 px above the bar while the one-row bar would not fit the roll; the bar's glass, as a surface of its own.
    LibraryLevels,
    /// An opt-in row of independent small glass pieces that share one frame copy and paint depth.
    ShapeRow,
    /// A3c: the soft edge's top and bottom bands (`soft_edge_wire`): not a glass surface, but read through the
    /// same hook, and falling back the same way (a failure turns the edge off: the bars are solid again).
    Edge,
}

/// ONE PLACE IN THE MARKUP THAT HOSTS A GLASS SURFACE, in the window's paint order (the order of [`TABLE`]). Its number
/// ([`GlassId::index`]) is its row in `GlassReg.reports` and `GlassReg.slots` and its `GlassIds` constant in
/// ui/structs.slint (`glass_registry_tests` checks each). One id a host, never two hosts an id (the module's head).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum GlassId {
    /// A/B Compare's A label (`pinlabel-a`), B label (`pinlabel-b`) and control bar (`ctlbar`), on the stage
    /// (main_window.slint).
    CompareA,
    CompareB,
    CompareBar,
    /// The colour space's note above the develop panel or the left pill (`csnote`): the note's first host.
    NoteStage,
    /// The info panel's minimised "i" stub (`infostub`, on the corner stub's shell, `CornerStub` in panels.slint).
    InfoStub,
    /// The opened info panel (`exifpanel`).
    Info,
    /// The right pill (`grpill`).
    RightPill,
    /// The colour space's note above the full-screen line's row (`fsnotebox`): the note's second host.
    NoteFs,
    ZoomControls,
    ZoomNavigator,
    /// LGLASS: the Library's five small surfaces over the roll, on `RollStage` (roll.slint), in its paint order: the floating
    /// heading (`floathead`, its picture `glasshead` in the headings' layer), the reading line (`dateline`, picture
    /// `glassline`), the note (`datenote`, picture `glassdates`), both pictures before the bar's area, and the bottom bar
    /// (`bottombar`, picture `glassbar` in the bar's area); then the upper bar of a narrow window (`levelsbar`, picture
    /// `glasslevels` in its area, after the bar's).
    LibraryHeading,
    LibraryLine,
    LibraryNote,
    LibraryBar,
    LibraryLevels,
    /// Settings (`setpanel`), then its section list's card (`secjump`).
    Settings,
    Sections,
    /// The browsing-speed popup (`spdpanel`).
    Speed,
    /// The Review panel (`selpanel`) and its jump list's card (`jumplist`), on the Review panel's shell (`ReviewPanel`,
    /// review_panel.slint).
    Review,
    Jump,
    /// The Library’s jump list and full label are above the pinned Review panel.
    RollJump,
    /// The Folders panel (`fppanel`, on its own shell `FoldersPanel`, folders_panel.slint).
    FoldersPanel,
    /// The notification toast (`toastcard`), then the notifications panel (`evpanel`).
    Toast,
    Events,
    /// The dialogs drawn before the floating EXIF panels, each on the dialog shell (modal_host.slint): the confirm dialog
    /// (`cfhost`), the unapplied-rotations reminder (`rothost`), the export sheet (its own card `dlgexp` on the shell's
    /// layer `exov`), the welcome panel (`welhost`), the "open with Falcon" prompt (`aschost`) and the update prompt
    /// (`updhost`).
    Confirm,
    RotReminder,
    Export,
    Welcome,
    AssocPrompt,
    UpdatePrompt,
    /// The floating EXIF panels ("View EXIF", up to four, `support::FLOAT_EXIF_MAX`), by their row in the window's
    /// `float-exif` (`fxp`, one host a row of the `for`: the host's id moves with its row).
    FloatExif0,
    FloatExif1,
    FloatExif2,
    FloatExif3,
    /// The Review panel's hover preview (`hprev`).
    Preview,
    /// The menus, each on the menu shell (`MenuPanel`, menu_panel.slint), in the file's order: the photo's right-click
    /// menu (`ctxmenu`), the Review tile's (`sctxmenu`), Settings' Language list (`langmenu`), the Sort menu
    /// (`sortmenu`), the folder row's menu (`rowmenu`) and the list behind its "…" (`rowlist`).
    PhotoMenu,
    TileMenu,
    LanguageList,
    SortMenu,
    RowMenu,
    RowList,
    /// The dialogs drawn after the menus, on the dialog shell: the font picker (its own card `dlgfont` on the layer
    /// `fonthost`), the delete-preset confirmation (`pdhost`) and the forget-display confirmation (`ddhost`).
    FontPicker,
    PresetDel,
    DisplayDel,
    /// The preload meter's own tooltip (`cmtip`).
    MeterTip,
    /// About (its own card `about-card` on the layer `abthost`), under the tooltip's layer.
    About,
    /// The tooltip (`tiplayer`), the window's last surface.
    Tip,
}

impl GlassId {
    /// Every id, in paint order.
    #[rustfmt::skip]
    pub(crate) const ALL: [GlassId; 47] = [
        GlassId::CompareA, GlassId::CompareB, GlassId::CompareBar, GlassId::NoteStage, GlassId::InfoStub, GlassId::Info,
        GlassId::RightPill, GlassId::NoteFs, GlassId::ZoomControls, GlassId::ZoomNavigator,
        GlassId::LibraryHeading, GlassId::LibraryLine, GlassId::LibraryNote,
        GlassId::LibraryBar, GlassId::LibraryLevels, GlassId::Settings, GlassId::Sections, GlassId::Speed, GlassId::Review, GlassId::Jump, GlassId::RollJump,
        GlassId::FoldersPanel, GlassId::Toast, GlassId::Events,
        GlassId::Confirm, GlassId::RotReminder, GlassId::Export, GlassId::Welcome, GlassId::AssocPrompt, GlassId::UpdatePrompt,
        GlassId::FloatExif0, GlassId::FloatExif1, GlassId::FloatExif2, GlassId::FloatExif3,
        GlassId::Preview, GlassId::PhotoMenu, GlassId::TileMenu, GlassId::LanguageList, GlassId::SortMenu,
        GlassId::RowMenu, GlassId::RowList,
        GlassId::FontPicker, GlassId::PresetDel, GlassId::DisplayDel, GlassId::MeterTip, GlassId::About, GlassId::Tip,
    ];

    /// Its row in the registry's two lists, and its `GlassIds` constant.
    pub(crate) const fn index(self) -> usize {
        self as usize
    }

    /// Its constant's name in `GlassIds` (ui/structs.slint).
    #[cfg(test)] // the rows and the source rule read it
    pub(crate) const fn name(self) -> &'static str {
        match self {
            GlassId::CompareA => "compare-a",
            GlassId::CompareB => "compare-b",
            GlassId::CompareBar => "compare-bar",
            GlassId::NoteStage => "note-stage",
            GlassId::InfoStub => "info-stub",
            GlassId::Info => "info",
            GlassId::RightPill => "right-pill",
            GlassId::NoteFs => "note-fs",
            GlassId::ZoomControls => "zoom-controls",
            GlassId::ZoomNavigator => "zoom-navigator",
            GlassId::LibraryHeading => "library-heading",
            GlassId::LibraryLine => "library-line",
            GlassId::LibraryNote => "library-note",
            GlassId::LibraryBar => "library-bar",
            GlassId::LibraryLevels => "library-levels",
            GlassId::RollJump => "roll-jump",
            GlassId::Settings => "settings",
            GlassId::Sections => "sections",
            GlassId::Speed => "speed",
            GlassId::Review => "review",
            GlassId::Jump => "jump",
            GlassId::FoldersPanel => "folders-panel",
            GlassId::Toast => "toast",
            GlassId::Events => "events",
            GlassId::Confirm => "confirm",
            GlassId::RotReminder => "rotation-reminder",
            GlassId::Export => "export",
            GlassId::Welcome => "welcome",
            GlassId::AssocPrompt => "assoc-prompt",
            GlassId::UpdatePrompt => "update-prompt",
            GlassId::FloatExif0 => "float-exif-0",
            GlassId::FloatExif1 => "float-exif-1",
            GlassId::FloatExif2 => "float-exif-2",
            GlassId::FloatExif3 => "float-exif-3",
            GlassId::Preview => "preview",
            GlassId::PhotoMenu => "photo-menu",
            GlassId::TileMenu => "tile-menu",
            GlassId::LanguageList => "language-list",
            GlassId::SortMenu => "sort-menu",
            GlassId::RowMenu => "row-menu",
            GlassId::RowList => "row-list",
            GlassId::FontPicker => "font-picker",
            GlassId::PresetDel => "preset-delete",
            GlassId::DisplayDel => "display-forget",
            GlassId::MeterTip => "meter-tip",
            GlassId::About => "about",
            GlassId::Tip => "tip",
        }
    }
}

/// A HOST THE PHOTO-FED ENGINE ALONE READS (step 1.3, job C): it reports through its `GlassSpot` like a host of the
/// table, but has no table row (the real backdrop never draws it). Its row in `GlassReg.reports` follows the table's
/// ([`SceneHost::index`]), and its `GlassIds` constant has that number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SceneHost {
    /// The develop panel (`rawpanel`), its minimised magnifier stub (`magstub`, on `CornerStub`), the full-screen cull
    /// card (`cullcard`) and the left pill (`glpill`).
    Raw,
    MagStub,
    Cull,
    LeftPill,
}

impl SceneHost {
    pub(crate) const ALL: [SceneHost; 4] = [SceneHost::Raw, SceneHost::MagStub, SceneHost::Cull, SceneHost::LeftPill];

    /// Its row in `GlassReg.reports`, after every table id's, and its `GlassIds` constant.
    pub(crate) const fn index(self) -> usize {
        GlassId::ALL.len() + self as usize
    }

    /// Its constant's name in `GlassIds` (ui/structs.slint).
    #[cfg(test)] // the rows and the source rule read it
    pub(crate) const fn name(self) -> &'static str {
        match self {
            SceneHost::Raw => "raw",
            SceneHost::MagStub => "mag-stub",
            SceneHost::Cull => "cull",
            SceneHost::LeftPill => "left-pill",
        }
    }
}

/// How many rows `GlassReg.reports` holds: one a reporting host, the table's and the photo-fed engine's own.
pub(crate) const REPORTS: usize = GlassId::ALL.len() + SceneHost::ALL.len();

/// Which look draws a row's glass, besides the new glass itself (`glass-on`, which the scene asks first). The markup's
/// `glass:` of the surface asks the same gate beside its spot's `fits`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    /// The new glass alone: the menus (`Theme.new-glass` in the shell), the tooltip (`glass-on`), the Library's five
    /// surfaces over the roll (`RollStage.glass`, which follows the look).
    Glass,
    /// The big panels' glass (`big-d`: the new glass with Settings, DEVELOPER, "Big panels" on and "Under the pointer"
    /// not off): Settings, its section list, the speed popup ("speed panel opens up from the title bar so counts as big
    /// panel"), the Review panel and its jump list, the notifications panel, the hover preview.
    BigPanels,
    /// The stage's look in A/B Compare (`scene-d`: the new glass in A/B Compare, where the photo-fed engine, which reads
    /// one photo, is blocked): the "i" stub, the right pill.
    Stage,
    /// The info panel's look on the real backdrop (`info-d`: the new glass in A/B Compare or in the panel's Full view;
    /// otherwise the photo-fed engine draws it).
    InfoLook,
    /// The dialogs' new look (`dlg-d`: the big panels' look, except under the Mac's separate title bar, where today's
    /// sheets stay): the ten dialogs.
    DialogLook,
}

/// A row's corner radius.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Radius {
    /// The panels' corner, `Theme.radius`.
    Panel,
    /// The tooltips' own corner, `Theme.radius-sm` (the tooltip, the colour space's note, the meter's tooltip, the
    /// Library's note "Putting the dates in order…").
    Small,
    /// The controls' corner, `Theme.radius-ctrl` (the Library's floating heading and its reading line, the floating label's
    /// 8).
    Ctrl,
    /// The rim of a frame round an opaque box, `Theme.space-1h` (the hover preview, 13 November 2026: its card's
    /// `GlassPanel` takes `corner-radius: Theme.space-1h`, so the glass's arc is centred on the photo box's corner and its
    /// rim is even all the way round).
    Rim,
}

/// A row's look under the pointer, as the glass is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Hover {
    /// None (the menus, for now, the owner: "for now"; the tooltips, the colour space's note, the toast).
    Zero,
    /// Held at this amount (the big panels at 1: at rest they wear the row "Under the pointer"'s look; the Library's five
    /// surfaces over the roll at 1: at rest they wear the medium panels' look under the pointer, the info panel's).
    Fixed(f32),
    /// The amount its host pushes (its spot's `hover`: eased under the pointer as a corner pill; 16 November 2026, small
    /// panels: A/B Compare's labels and bar; the "i" stub, the right pill, the floating EXIF panels).
    Pushed,
    /// The pushed amount, but held at 1 while its view is the sheet ([`Pick::ByView`]): 16 November 2026 (the medium
    /// panel), the info panel's Full view is a sheet one works in; it does not lighten when the pointer leaves. On every
    /// platform (7 December 2026, the owner: "the mac must have consistent looks to the windows version").
    HeldOnSheet,
}

/// Which surface a row's host is this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Pick {
    /// Always this one.
    One(Surface),
    /// Picked by the host's view: `full` while `sheet` says the view is a sheet this frame, else `normal`. The sheet is its
    /// own solid look without its glass, whatever the row's [`Fallback`] says of the other (lane G, G1: the info panel's Full
    /// view, `info-view == 2`, is today's solid surface without it; its Standard and Simple views show the frost).
    ByView { sheet: fn(&ui::MainWindow) -> bool, normal: Surface, full: Surface },
}

impl Pick {
    /// Whether the host is `s` in some view.
    pub(crate) fn has(&self, s: Surface) -> bool {
        match *self {
            Pick::One(one) => one == s,
            Pick::ByView { normal, full, .. } => normal == s || full == s,
        }
    }

    /// Its surfaces, each view's.
    pub(crate) fn surfaces(&self) -> impl Iterator<Item = Surface> {
        match *self {
            Pick::One(one) => [Some(one), None],
            Pick::ByView { normal, full, .. } => [Some(normal), Some(full)],
        }
        .into_iter()
        .flatten()
    }
}

/// What a row's surface shows in a frame without its glass (`glass_trial::d_legacy_frost` counts the frost ones, which
/// keep the old compositor running).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fallback {
    /// The legacy frost (the menus, A/B Compare's pieces, the "i" stub, the info panel's Standard and Simple views, the right
    /// pill, the floating EXIF panels).
    Frost,
    /// Its own solid look (the speed popup's, the big panels' and the toast's solid surface, the dark tooltips, the
    /// Library's five surfaces over the roll).
    Solid,
}

/// A `BigGlass` flag a row's surface keeps ("its glass is drawn this frame", which its inks follow): read, then written.
pub(crate) type BigFlag = (fn(&ui::BigGlass<'_>) -> bool, fn(&ui::BigGlass<'_>, bool));

/// ONE ROW OF THE TABLE: one host, as the scene, the slot writes and the frost list read it.
pub(crate) struct Row {
    pub id: GlassId,
    pub surface: Pick,
    /// Whether the host is mounted: ONE named root property, the very one its `if` reads (always true for a host that is
    /// always mounted; its spot then pushes no size while it does not show).
    pub mounted: fn(&ui::MainWindow) -> bool,
    pub gate: Gate,
    /// Not while the window is hosted under the Mac's separate title bar (`mac-experiment-host`): today's dark look there.
    pub dark_under_mac_bar: bool,
    pub radius: Radius,
    pub hover: Hover,
    pub fallback: Fallback,
    pub big: Option<BigFlag>,
    /// What a row carries beyond its shape, set on its spot (a button's darker patch, a row's light, a hole).
    pub extra: Option<fn(&ui::MainWindow, &mut Spot)>,
}

impl Row {
    pub(crate) const fn index(&self) -> usize {
        self.id.index()
    }

    /// Whether its surface `s` is its own solid look without its glass (no legacy frost): the row's [`Fallback`], or the
    /// sheet of a view-picked row.
    pub(crate) fn solid_without_glass(&self, s: Surface) -> bool {
        self.fallback == Fallback::Solid || matches!(self.surface, Pick::ByView { full, .. } if full == s)
    }
}

/// Mount conditions shared by more than one row.
fn compare(w: &ui::MainWindow) -> bool {
    w.get_compare()
}

/// The Library's roll and the surfaces mounted over it (`library-mounted`, the `if` of `rollstage` in main_window.slint).
fn library(w: &ui::MainWindow) -> bool {
    w.get_library_mounted()
}

/// The floating EXIF panel of row `i`: mounted while the panels' `if` holds (`float-exif-mounted`) and the `for` has a row
/// `i` (the list's length; a panel closed below moves the ones above it down a row, and their hosts take the row's id).
fn float_exif(w: &ui::MainWindow, i: usize) -> bool {
    w.get_float_exif_mounted() && w.get_float_exif().row_count() > i
}

/// A/B Compare's bar: the darker patch under Fit and Center (the owner's "C"; stage 5d) while `glass-cmpback-on`. The bar
/// pushes their rectangles in stage px (no width while Fit's face is solid: no patch there).
fn compare_bar_patches(w: &ui::MainWindow, s: &mut Spot) {
    if w.get_glass_cmpback_on() {
        let on_window = stage_to_window(w);
        s.backing = Some(Patches::Bar([on_window(w.get_glass_back_cfit()), on_window(w.get_glass_back_ccenter())]));
    }
}

/// The info panel: the light under its armed row (A9, version 1, `glass-rowlight-on`) and the darker patch under Flag and
/// Reject (`glass-back-on`), in every view, as the photo-fed engine draws them (each pushed in stage px, which that
/// engine reads).
fn info_extras(w: &ui::MainWindow, s: &mut Spot) {
    let (light, back) = (w.get_glass_rowlight_on(), w.get_glass_back_on());
    if !light && !back {
        return;
    }
    let on_window = stage_to_window(w);
    if light {
        s.light = Some(RowLight { rect: on_window(w.get_glass_rowlight()), soft: w.get_glass_rowglow_soft() });
    }
    if back {
        s.backing = Some(Patches::Buttons([on_window(w.get_glass_back_flag()), on_window(w.get_glass_back_rej())]));
    }
}

/// The hover preview: its photo box (the frame inset by its rim, the row's corner, on every side; opaque `Theme.stage`
/// under the photo) is its hole: the glass is drawn only round it.
fn preview_hole(_: &ui::MainWindow, s: &mut Spot) {
    let (r, rim) = (s.rect, s.radius);
    s.hole = Some([r[0] + rim, r[1] + rim, r[2] - 2.0 * rim, r[3] - 2.0 * rim]);
}

/// A stage rectangle (stage logical px) in the window: the stage's place in it added.
fn stage_to_window(w: &ui::MainWindow) -> impl Fn(ui::GlassRect) -> [f32; 4] {
    let (ox, oy) = (w.get_stage_x(), w.get_content_top());
    move |g| [g.x + ox, g.y + oy, g.w, g.h]
}

/// A dialog's row. A8 (16 November 2026; S1, the owner's pick "A3; S1"): every dialog is a big panel ("the earlier decided
/// ones that uses that Q7-G/K2b material all count towards big panels"), in the big panels' glass at the panels' corner,
/// hover held at 1, with the dialogs' new look (`dlg-d`), while its dim's one condition holds (`dim-<key>`, the very
/// property its host's `if` reads); without its glass today's solid sheet; its `BigGlass` flag (its inks and its blocks
/// follow it).
const fn dialog(id: GlassId, surface: Surface, mounted: fn(&ui::MainWindow) -> bool, big: BigFlag) -> Row {
    Row { id, surface: Pick::One(surface), mounted, gate: Gate::DialogLook, dark_under_mac_bar: false, radius: Radius::Panel,
          hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: Some(big), extra: None }
}

/// THE TABLE: one row an id, in the window's paint order (the order of [`GlassId`]; `glass_registry_tests` checks both).
#[rustfmt::skip]
pub(crate) const TABLE: [Row; 47] = [
    // Stage 5d (BRIEF-5 A1 and C4): A/B Compare's two labels and its bar, the pills' thin glass, painted on the stage;
    // each eased under the pointer as a corner pill (16 November 2026, small panels: this replaces AB6 of 14 November,
    // which held the bar at the hovered look); without it the frost. The bar carries the darker patch under Fit and
    // Center.
    Row { id: GlassId::CompareA, surface: Pick::One(Surface::CompareA), mounted: compare, gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Pushed, fallback: Fallback::Frost, big: None, extra: None },
    Row { id: GlassId::CompareB, surface: Pick::One(Surface::CompareB), mounted: compare, gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Pushed, fallback: Fallback::Frost, big: None, extra: None },
    Row { id: GlassId::CompareBar, surface: Pick::One(Surface::CompareBar), mounted: compare, gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Pushed, fallback: Fallback::Frost, big: None,
          extra: Some(compare_bar_patches) },
    // A7 (P5 B, the owner's pick: "the tooltips' glass"): the colour space's note, in the tooltips' glass at their corner,
    // while it shows; without its glass, and under the Mac's separate title bar, today's dark note. Two hosts (the
    // stage's, above the develop panel or the left pill; the full-screen line's), one shows at a time.
    Row { id: GlassId::NoteStage, surface: Pick::One(Surface::Note), mounted: |w| w.get_cs_note_stage(), gate: Gate::Glass,
          dark_under_mac_bar: true, radius: Radius::Small, hover: Hover::Zero, fallback: Fallback::Solid, big: None, extra: None },
    // Lane G, G2: the "i" stub in A/B Compare (`scene-d`; otherwise the photo-fed engine has it), the panels' glass, eased
    // under the pointer; without it the frost. (A selection never arms in A/B Compare, `bulk-actions-armed`.)
    Row { id: GlassId::InfoStub, surface: Pick::One(Surface::InfoStub), mounted: |w| w.get_info_stub_mounted(), gate: Gate::Stage,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Pushed, fallback: Fallback::Frost, big: None, extra: None },
    // Lane G: the opened info panel on the real backdrop (`info-d`; otherwise the photo-fed engine has it). G1: its Full
    // view, the floating EXIF panels' material, a sheet; G2: in A/B Compare its Standard or Simple view, the panels' own
    // glass, with what it carries there (the row light, the patches under Flag and Reject).
    Row { id: GlassId::Info, surface: Pick::ByView { sheet: |w| w.get_info_view() == 2, normal: Surface::Info, full: Surface::InfoFull },
          mounted: |w| w.get_info_panel_mounted(), gate: Gate::InfoLook, dark_under_mac_bar: false, radius: Radius::Panel,
          hover: Hover::HeldOnSheet, fallback: Fallback::Frost, big: None, extra: Some(info_extras) },
    // Lane G, G2: the right pill in A/B Compare, the pills' thin glass, eased under the pointer.
    Row { id: GlassId::RightPill, surface: Pick::One(Surface::RightPill), mounted: |w| w.get_rpill_mounted(), gate: Gate::Stage,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Pushed, fallback: Fallback::Frost, big: None, extra: None },
    Row { id: GlassId::NoteFs, surface: Pick::One(Surface::Note), mounted: |w| w.get_cs_note_fs(), gate: Gate::Glass,
          dark_under_mac_bar: true, radius: Radius::Small, hover: Hover::Zero, fallback: Fallback::Solid, big: None, extra: None },
    // Above the image/RAW controls, including their full-screen and legacy forms.
    Row { id: GlassId::ZoomControls, surface: Pick::One(Surface::ZoomControls), mounted: |w| w.get_zoom_panel_mounted(), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: None, extra: None },
    Row { id: GlassId::ZoomNavigator, surface: Pick::One(Surface::ZoomNavigator), mounted: |w| w.get_navigator_mounted(), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: None, extra: None },
    // LGLASS (25 November 2026; the owner's bar of 15 November, glass "as the corner pills", and their "B": the floating
    // heading and the note in this job too): the Library's surfaces over the roll (five with the upper bar), each the corner pills' glass at
    // its own corner (the heading and the reading line the floating label's 8, the note the tooltips' 6, the bar the
    // panels' 12), without its glass today's solid surface. Each held at the look under the pointer at 1, as the big
    // panels and the info panel's Full view hold it, on both platforms (LGLASS2; the owner, 25 November
    // 2026: "these new small glass pieces should use the darkened glass (reuse the same glass for the hovered state of
    // medium glass pieces like exif panel that should make the contrast more acceptable) instead to boost
    // readability"): the info panel's glass under the pointer, the dark fill over the darkened glass; the pointer over
    // them changes nothing. Mounted while the Library is (`library-mounted`, the `if` of `rollstage`); each spot pushes
    // no size while its surface does not show.
    Row { id: GlassId::LibraryHeading, surface: Pick::One(Surface::LibraryHeading), mounted: library, gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Ctrl, hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: None, extra: None },
    Row { id: GlassId::LibraryLine, surface: Pick::One(Surface::LibraryLine), mounted: library, gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Ctrl, hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: None, extra: None },
    Row { id: GlassId::LibraryNote, surface: Pick::One(Surface::LibraryNote), mounted: library, gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Small, hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: None, extra: None },
    Row { id: GlassId::LibraryBar, surface: Pick::One(Surface::LibraryBar), mounted: library, gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: None, extra: None },
    // The upper bar of a narrow window: the bar's row, as a surface of its own (its spot reports no size while the
    // levels stand in the bar).
    Row { id: GlassId::LibraryLevels, surface: Pick::One(Surface::LibraryLevels), mounted: library, gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: None, extra: None },
    // Lane G, G4 (the owner, 13 November: "the big panels like settings, review, notifications ... should have the same
    // material as the hovered state of the exif panel"): Settings, hover held at 1; without its glass today's solid panel;
    // its `BigGlass` flag (its inks and its blocks follow it).
    Row { id: GlassId::Settings, surface: Pick::One(Surface::Settings), mounted: |w| w.get_settings_open(), gate: Gate::BigPanels,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid,
          big: Some((|b| b.get_set(), |b, v| b.set_set(v))), extra: None },
    // Lane H (the owner, 13 November: "speed panel, the background rectangle in the jump menu"): the big panels' glass;
    // at Settings, DEVELOPER, "Menus' glass" "5 px, 5 : 1" (the default) the menus' frosted glass (LGLASS3,
    // the owner: "the font list and jump lists should use the menu glass too"; `Surface::wears_menu_glass`), as the
    // Review panel's jump list below. Settings' section list's card, drawn over the panel, while it shows inside Settings.
    Row { id: GlassId::Sections, surface: Pick::One(Surface::Sections), mounted: |w| w.get_secj_mounted(), gate: Gate::BigPanels,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: None, extra: None },
    // The browse-speed panel's `BigGlass` flag: its one block (the Ultrafast switch row, 7 December 2026) follows it.
    Row { id: GlassId::Speed, surface: Pick::One(Surface::Speed), mounted: |w| w.get_loading_open(), gate: Gate::BigPanels,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid,
          big: Some((|b| b.get_spd(), |b, v| b.set_spd(v))), extra: None },
    // Lane G, G4: the Review panel, as Settings (in the window after the stage, before the toast; its own blocks follow its
    // flag). Lane H: its jump list's card, drawn over the panel, while it shows; it moves with every pointer move.
    Row { id: GlassId::Review, surface: Pick::One(Surface::Review), mounted: |w| w.get_review_mounted(), gate: Gate::BigPanels,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid,
          big: Some((|b| b.get_sel(), |b, v| b.set_sel(v))), extra: None },
    Row { id: GlassId::Jump, surface: Pick::One(Surface::Jump), mounted: |w| w.get_jump_mounted(), gate: Gate::BigPanels,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: None, extra: None },
    // Same material as Review's list, separate slot through both fades.
    Row { id: GlassId::RollJump, surface: Pick::One(Surface::RollJump),
          mounted: |w| library(w) && w.get_roll_jump_shown() && w.get_roll_jump_labels().row_count() > 0, gate: Gate::BigPanels,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: None, extra: None },
    // Stage 6 (the owner, 18 November 2026: "the folder panel count as a big panel like any other ones opens from the top
    // bar"): the Folders panel, as the Review panel (it stands in the same place, so the two never show together); its
    // tree's block follows its flag.
    Row { id: GlassId::FoldersPanel, surface: Pick::One(Surface::FoldersPanel), mounted: |w| w.get_folders_panel_mounted(),
          gate: Gate::BigPanels, dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid,
          big: Some((|b| b.get_fp(), |b, v| b.set_fp(v))), extra: None },
    // Stage 5c (the owner, 12 November: "Also use menu's glass for the notification toast"): always mounted (its spot
    // pushes its rectangle while it shows at all, its fade included, and no size otherwise), no look under the pointer;
    // without its glass today's solid card.
    Row { id: GlassId::Toast, surface: Pick::One(Surface::Toast), mounted: |_| true, gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Zero, fallback: Fallback::Solid, big: None, extra: None },
    // Lane G, G4: the notifications panel, as Settings (after the toast, which fades out beneath it).
    Row { id: GlassId::Events, surface: Pick::One(Surface::Events), mounted: |w| w.get_notif_open(), gate: Gate::BigPanels,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Fixed(1.0), fallback: Fallback::Solid,
          big: Some((|b| b.get_ev(), |b, v| b.set_ev(v))), extra: None },
    // The dialogs drawn before the floating EXIF panels.
    dialog(GlassId::Confirm, Surface::Confirm, |w| w.get_dim_cf(), (|b| b.get_cf(), |b, v| b.set_cf(v))),
    dialog(GlassId::RotReminder, Surface::RotReminder, |w| w.get_dim_rot(), (|b| b.get_rot(), |b, v| b.set_rot(v))),
    dialog(GlassId::Export, Surface::Export, |w| w.get_dim_exp(), (|b| b.get_exp(), |b, v| b.set_exp(v))),
    dialog(GlassId::Welcome, Surface::Welcome, |w| w.get_dim_wel(), (|b| b.get_wel(), |b, v| b.set_wel(v))),
    dialog(GlassId::AssocPrompt, Surface::AssocPrompt, |w| w.get_dim_asc(), (|b| b.get_asc(), |b, v| b.set_asc(v))),
    dialog(GlassId::UpdatePrompt, Surface::UpdatePrompt, |w| w.get_dim_upd(), (|b| b.get_upd(), |b, v| b.set_upd(v))),
    // Stage 5b: the floating EXIF panels ("View EXIF"), the menus' glass with the panels' 11 px rim, each eased under the
    // pointer; without it the frost.
    Row { id: GlassId::FloatExif0, surface: Pick::One(Surface::FloatExif(0)), mounted: |w| float_exif(w, 0), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Pushed, fallback: Fallback::Frost, big: None, extra: None },
    Row { id: GlassId::FloatExif1, surface: Pick::One(Surface::FloatExif(1)), mounted: |w| float_exif(w, 1), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Pushed, fallback: Fallback::Frost, big: None, extra: None },
    Row { id: GlassId::FloatExif2, surface: Pick::One(Surface::FloatExif(2)), mounted: |w| float_exif(w, 2), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Pushed, fallback: Fallback::Frost, big: None, extra: None },
    Row { id: GlassId::FloatExif3, surface: Pick::One(Surface::FloatExif(3)), mounted: |w| float_exif(w, 3), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Pushed, fallback: Fallback::Frost, big: None, extra: None },
    // Lane H, H5 (the owner, 13 November: "Apply to hover preview too"): the hover preview's frame in the big panels'
    // glass, at its rim's corner, its photo box its hole; without its glass today's solid frame.
    Row { id: GlassId::Preview, surface: Pick::One(Surface::Preview), mounted: |w| w.get_preview_mounted(), gate: Gate::BigPanels,
          dark_under_mac_bar: false, radius: Radius::Rim, hover: Hover::Fixed(1.0), fallback: Fallback::Solid, big: None,
          extra: Some(preview_hole) },
    // Stage 5c and lane H: the menus' glass, no look under the pointer; without it the frost. Settings,
    // DEVELOPER, "Menus' glass" chooses (`Surface::material_with`): at "5 px, 5 : 1", the default, the menus' frosted glass
    // (LGLASS3); at "Big panels' glass" the big panels' glass (LGLASS2); at "Today" the menus' glass.
    Row { id: GlassId::PhotoMenu, surface: Pick::One(Surface::PhotoMenu), mounted: |w| w.get_ctx_open(), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Zero, fallback: Fallback::Frost, big: None, extra: None },
    Row { id: GlassId::TileMenu, surface: Pick::One(Surface::TileMenu), mounted: |w| w.get_sel_ctx_open(), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Zero, fallback: Fallback::Frost, big: None, extra: None },
    Row { id: GlassId::LanguageList, surface: Pick::One(Surface::LanguageList), mounted: |w| w.get_language_menu_open(), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Zero, fallback: Fallback::Frost, big: None, extra: None },
    Row { id: GlassId::SortMenu, surface: Pick::One(Surface::SortMenu), mounted: |w| w.get_sort_open(), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Zero, fallback: Fallback::Frost, big: None, extra: None },
    Row { id: GlassId::RowMenu, surface: Pick::One(Surface::RowMenu), mounted: |w| w.get_row_menu_open(), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Zero, fallback: Fallback::Frost, big: None, extra: None },
    Row { id: GlassId::RowList, surface: Pick::One(Surface::RowList), mounted: |w| w.get_row_list_open(), gate: Gate::Glass,
          dark_under_mac_bar: false, radius: Radius::Panel, hover: Hover::Zero, fallback: Fallback::Frost, big: None, extra: None },
    // The dialogs drawn after the menus. The font picker (the export sheet's font list) wears the menus' frosted glass on
    // Windows at "Menus' glass" "5 px, 5 : 1", the default (LGLASS3, `Surface::wears_menu_glass`).
    dialog(GlassId::FontPicker, Surface::FontPicker, |w| w.get_dim_font(), (|b| b.get_font(), |b, v| b.set_font(v))),
    dialog(GlassId::PresetDel, Surface::PresetDel, |w| w.get_dim_pdel(), (|b| b.get_pdel(), |b, v| b.set_pdel(v))),
    dialog(GlassId::DisplayDel, Surface::DisplayDel, |w| w.get_dim_ddel(), (|b| b.get_ddel(), |b, v| b.set_ddel(v))),
    // A7 (P5 B): the preload meter's own tooltip, in the tooltips' glass, as the tooltip (always mounted; its spot pushes no
    // size while it does not show).
    Row { id: GlassId::MeterTip, surface: Pick::One(Surface::MeterTip), mounted: |_| true, gate: Gate::Glass,
          dark_under_mac_bar: true, radius: Radius::Small, hover: Hover::Zero, fallback: Fallback::Solid, big: None, extra: None },
    // About, a dialog like the others, under the tooltip's layer.
    dialog(GlassId::About, Surface::About, |w| w.get_dim_abt(), (|b| b.get_abt(), |b, v| b.set_abt(v))),
    // A4 (LB8 A, the owner, 15 November 2026: a tooltip is "Glass, like the corner pills."): always mounted (its spot
    // pushes no size while it does not show), at its own corner, no look under the pointer; without its glass, and under
    // the Mac's separate title bar, today's dark tooltip.
    Row { id: GlassId::Tip, surface: Pick::One(Surface::Tip), mounted: |_| true, gate: Gate::Glass,
          dark_under_mac_bar: true, radius: Radius::Small, hover: Hover::Zero, fallback: Fallback::Solid, big: None, extra: None },
];

/// The row of `id`.
#[cfg(test)] // the rows read it
pub(crate) fn row(id: GlassId) -> &'static Row {
    &TABLE[id.index()]
}

/// The row whose surface is `s` in some view, if `s` is on the registry (the first, for a surface with two hosts: theirs
/// are one row's values).
pub(crate) fn row_for(s: Surface) -> Option<&'static Row> {
    TABLE.iter().find(|r| r.surface.has(s))
}

/// One host's surface this frame, as the scene takes it (window logical px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spot {
    pub surface: Surface,
    pub rect: [f32; 4],
    pub radius: f32,
    pub hover: f32,
    /// The darker patch under up to two of its buttons.
    pub backing: Option<Patches>,
    /// The light under its armed row.
    pub light: Option<RowLight>,
    /// The part drawn without glass, which an opaque box of the surface's own covers (window logical px).
    pub hole: Option<[f32; 4]>,
}

/// The darker patch under up to two buttons on a surface (the rule is the owner's "C" of 16 November 2026): each button's
/// rectangle, window logical px (one of no size = no patch under it). The planner's corner and level for each kind:
/// `glass_trial::d_surface`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Patches {
    /// A/B Compare's bar, under Fit and Center: the controls' corner and the zoom button's level.
    Bar([[f32; 4]; 2]),
    /// The info panel, under Flag and Reject: the buttons' corner and the panels' level, as the photo-fed engine draws it.
    Buttons([[f32; 4]; 2]),
}

/// The light under a surface's armed row: its rectangle (window logical px) and its softness. Its corner and strength:
/// `glass_trial::d_surface`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RowLight {
    pub rect: [f32; 4],
    pub soft: f32,
}

/// ONE FRAME'S READING OF THE REGISTRY, made in `BeforeRendering`: each look gate and the hosts' reports read once, when a
/// row first asks (with nothing open nothing past the gates and the mount conditions is read).
pub(crate) struct Frame<'a> {
    app: &'a ui::MainWindow,
    /// `big-d`, `scene-d`, `info-d`, `dlg-d`, each once read.
    gates: [Cell<Option<bool>>; 4],
    reports: OnceCell<slint::ModelRc<ui::GlassReport>>,
}

impl<'a> Frame<'a> {
    pub(crate) fn new(app: &'a ui::MainWindow) -> Self {
        Frame { app, gates: Default::default(), reports: OnceCell::new() }
    }

    fn gate(&self, g: Gate) -> bool {
        let (k, read): (usize, fn(&ui::MainWindow) -> bool) = match g {
            Gate::Glass => return true,
            Gate::BigPanels => (0, |w| w.get_big_d()),
            Gate::Stage => (1, |w| w.get_scene_d()),
            Gate::InfoLook => (2, |w| w.get_info_d()),
            Gate::DialogLook => (3, |w| w.get_dlg_d()),
        };
        self.gates[k].get().unwrap_or_else(|| {
            let v = read(self.app);
            self.gates[k].set(Some(v));
            v
        })
    }

    fn report(&self, id: GlassId) -> ui::GlassReport {
        self.reports.get_or_init(|| self.app.global::<ui::GlassReg>().get_reports()).row_data(id.index()).unwrap_or_default()
    }

    /// The row's surface this frame, or None: its gate, its mount condition, its reported rectangle (LIVENESS: absent
    /// unless mounted with a rectangle of some size), in that order, so a closed host costs its mount condition alone.
    fn spot(&self, row: &Row) -> Option<Spot> {
        if !self.gate(row.gate) || !(row.mounted)(self.app) {
            return None;
        }
        let report = self.report(row.id);
        let g = report.rect;
        if !(g.w > 0.0 && g.h > 0.0) || (row.dark_under_mac_bar && self.app.get_mac_experiment_host()) {
            return None;
        }
        let theme = self.app.global::<ui::Theme>();
        let radius = match row.radius {
            Radius::Panel => theme.get_radius(),
            Radius::Small => theme.get_radius_sm(),
            Radius::Ctrl => theme.get_radius_ctrl(),
            Radius::Rim => theme.get_space_1h(),
        };
        let (surface, sheet) = match row.surface {
            Pick::One(s) => (s, false),
            Pick::ByView { sheet, normal, full } => {
                let sheet = sheet(self.app);
                (if sheet { full } else { normal }, sheet)
            }
        };
        let hover = match row.hover {
            Hover::Zero => 0.0,
            Hover::Fixed(h) => h,
            Hover::Pushed => report.hover,
            Hover::HeldOnSheet if sheet => 1.0,
            Hover::HeldOnSheet => report.hover,
        };
        let mut s = Spot { surface, rect: [g.x, g.y, g.w, g.h], radius, hover, backing: None, light: None, hole: None };
        if let Some(extra) = row.extra {
            extra(self.app, &mut s);
        }
        Some(s)
    }
}

/// Hands `take` the surface of each of the table's rows present this frame, in paint order: the scene
/// (`glass_trial::d_scene`).
pub(crate) fn spots(frame: &Frame<'_>, mut take: impl FnMut(Spot)) {
    for row in &TABLE {
        if let Some(s) = frame.spot(row) {
            take(s);
        }
    }
}

/// Writes every row's slot for this frame (`slot_of`: the slot of its planned tile, or off), A ROW ONLY WHERE IT DIFFERS
/// from what is there. What Slint does on a row write (i-slint-core 1.17, `ModelNotify::row_changed`): a list keeps ONE
/// dirty flag for its rows; a write to row j raises it once any binding has read row j, and every binding that read ANY
/// row of the list depends on it. So a write to the speed popup's row also marks the always-mounted tooltip's `fits`
/// and picture dirty (they re-evaluate to the same value): an equal write would do that in every frame, and a changed
/// write in `BeforeRendering` asks for another frame.
pub(crate) fn write_slots(app: &ui::MainWindow, slot_of: impl Fn(&Row) -> ui::GlassSlot) {
    let slots = app.global::<ui::GlassReg>().get_slots();
    for row in &TABLE {
        let want = slot_of(row);
        if slots.row_data(row.index()).is_some_and(|have| have != want) {
            slots.set_row_data(row.index(), want);
        }
    }
}

/// The glass canvas of the real backdrop, `GlassReg.canvas`: the image every registry picture and the title bar's grouped
/// glass (`tbrow`, main_window.slint) draw from, handed over at turn-on, when it grows and at release.
pub(crate) fn set_canvas(app: &ui::MainWindow, image: slint::Image) {
    app.global::<ui::GlassReg>().set_canvas(image);
}

/// The registry's two lists, made with their full length once with the window, before any host can push (a push past
/// the list is dropped); wherever a window is made: the app's `main`, the test rig, the picture lanes' `rig`. The reports
/// hold a row a reporting host (the table's and the photo-fed engine's own, [`REPORTS`]), the slots a row a table id.
/// The window builds the hosts that are open from its start inside `MainWindow::new`, before this runs, so their first
/// push was dropped: `GlassReg.made` counted up makes every spot push again (`GlassSpot`'s `changed made`).
pub(crate) fn init(app: &ui::MainWindow) {
    let reg = app.global::<ui::GlassReg>();
    let n = GlassId::ALL.len();
    let mut made = false;
    if reg.get_reports().row_count() < REPORTS {
        reg.set_reports(slint::ModelRc::new(slint::VecModel::from(vec![ui::GlassReport::default(); REPORTS])));
        made = true;
    }
    if reg.get_slots().row_count() < n {
        reg.set_slots(slint::ModelRc::new(slint::VecModel::from(vec![ui::GlassSlot::default(); n])));
    }
    if made {
        reg.set_made(reg.get_made() + 1);
    }
}

/// What the host of `id` last reported (the confirm dialog's blocks, `glass_trial::big_blocks`; a test or a picture lane
/// reading where a surface is).
pub(crate) fn report(app: &ui::MainWindow, id: GlassId) -> ui::GlassReport {
    app.global::<ui::GlassReg>().get_reports().row_data(id.index()).unwrap_or_default()
}

/// What the photo-fed engine's own host `h` last reported.
#[cfg(test)] // the rows and the picture lanes read it
pub(crate) fn scene_report(app: &ui::MainWindow, h: SceneHost) -> ui::GlassReport {
    app.global::<ui::GlassReg>().get_reports().row_data(h.index()).unwrap_or_default()
}

/// The reports of the rows `rows` (each a [`GlassId::index`] or a [`SceneHost::index`]), the list read once: the photo-fed
/// engine's seven panels, each frame.
pub(crate) fn reports<const N: usize>(app: &ui::MainWindow, rows: [usize; N]) -> [ui::GlassReport; N] {
    let list = app.global::<ui::GlassReg>().get_reports();
    rows.map(|i| list.row_data(i).unwrap_or_default())
}

/// The slot of `id` as it stands.
#[cfg(test)] // the rows read it
pub(crate) fn slot(app: &ui::MainWindow, id: GlassId) -> ui::GlassSlot {
    app.global::<ui::GlassReg>().get_slots().row_data(id.index()).unwrap_or_default()
}

/// Sets the slot of `id` (a test or a picture lane standing in for `BeforeRendering`), only where it differs.
#[cfg(test)] // the rows and the picture lanes write it
pub(crate) fn set_slot(app: &ui::MainWindow, id: GlassId, s: ui::GlassSlot) {
    let slots = app.global::<ui::GlassReg>().get_slots();
    if slots.row_data(id.index()).is_some_and(|have| have != s) {
        slots.set_row_data(id.index(), s);
    }
}

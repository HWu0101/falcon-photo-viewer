//! The glass trial, stage 5a (12 November 2026, branch `claude/glass-trial`): THE REAL BACKDROP.
//!
//! Brief: `memory_archive/rounds/2026-11-12_glass_trial/BRIEF-5.md` (C0, C1) and `BRIEF-5-LANE-A.md`.
//! The surfaces that used the legacy blur and lie over things the scene model cannot see (the floating
//! EXIF panels, the four menus, the A/B Compare bar and labels; wired in stages 5b to 5d) take their
//! glass from what Slint has just drawn beneath them in the same frame. Falcon's patched FemtoVG renderer
//! (`vendor/i-slint-renderer-femtovg`, `backdrop.rs`) calls [`Hook`] when it reaches a surface's glass
//! `Image`; the hook copies the part of the frame the glass reads and draws that surface's glass into its
//! tile of this module's canvas, which the `Image` then shows.
//!
//! - [`Surface::material_with`] selects the material for each surface this frame (its own, [`Surface::material`], or
//!   for a menu the one Settings, DEVELOPER, "Menus' glass" chooses: [`MenuGlass`]), which its tile carries to the hook
//!   ([`Tile::material`]). The single-shape paths warm their
//!   pipelines, frost targets, frame copy and bind groups when the glass turns on ([`Backdrop::new`]).
//!   An optional [`ShapeRow`] uses the pills' material. Its first draw creates the grouped final pipeline,
//!   which composites all its pieces into one tile at their shared paint depth.
//! - Each frame, before rendering ([`Backdrop::begin_frame`]), the surfaces' tiles are laid out from the
//!   rectangles Slint pushes ([`plan`]); the renderer then places each one where Slint actually draws it.
//! - A big panel's glass (job 5, 18 November 2026) is kept while nothing beneath it changes: its encoder still runs
//!   in every frame and writes its tile, but the graphics card compares what lies beneath with the last frame's and
//!   the heavy passes draw nothing when it is the same and no number they draw from changed; the tile is then the
//!   kept clean glass with this frame's blocks over it, the same bytes the full path draws (`PanelKept`; the test
//!   switch `FALCON_PANEL_KEEP=0` makes it whole in every frame, [`panel_keep`]).
//! - In the frame a surface fails, the renderer draws nothing for it (never an old or another surface's
//!   picture); from the next frame it shows its fallback, with a line in the log ([`Fallbacks`]). A
//!   structural cause (its glass inside a Slint layer: it would go stale) holds for the session; a
//!   transient one (a size mismatch, a GPU error, an unreadable frame) for about a second, then the glass
//!   is re-armed, at most three times per surface before it holds for the session.
//! - With legacy blur chosen nothing here exists: no marker is registered and the swapchain is upstream's.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use falcon_gpu::glass::{self, GlassKit, GlassParams, GlassRenderer, GlassShape};
use falcon_gpu::panel_glass::{self, PanelBlocks, PanelGlass, PanelKept};
use i_slint_renderer_femtovg::backdrop::{self, BackdropHook, BackdropRequest, MarkerStat};
use slint::wgpu_29::wgpu;

use crate::soft_edge_wire::{self, EdgeGpu};

pub(crate) mod bar_glass;
pub(crate) mod ease;
mod shape_row;
pub(crate) use shape_row::ShapeRow;

/// A surface that takes the real backdrop's glass: declared with the glass registry (`glass_registry.rs`, which the picture
/// lanes compile by `#[path]`), its glass, rim and kind here.
pub(crate) use crate::glass_registry::Surface;

/// THE OWNER'S KINDS OF GLASS SURFACE (16 November 2026, on the second test build), which decide a surface's glass:
/// - A BIG PANEL ("speed panel opens up from the title bar so counts as big panel"; "the earlier decided ones that uses
///   that Q7-G/K2b material all count towards big panels - which means another characteristic of big panel is that they
///   use big buttons (compared to the small flag/reject buttons in exifr) and sometimes sub sections inside it"):
///   Settings, the Review panel, the notifications panel, the speed popup, and the dialogs. The big panels' glass.
/// - AN EXTENSION OF A BIG PANEL ("extensions of big panels inherit their glass behavior, for example the jump list and
///   hover preview"): the cards of the three jump lists and the hover preview's frame. Their panel's glass; the jump
///   lists, and the export sheet's font list, the menus' frosted glass at that step of "Menus' glass", the default
///   (LGLASS3, the owner: "the font list and jump lists should use the menu glass too"; [`Surface::wears_menu_glass`]).
/// - A MEDIUM PANEL ("I think now the detailed exif panel should be outside of the list of big panels, and in a new
///   category of medium panel"; "normal exif panel is medium panel"): the info panel, its normal and its detailed (full)
///   view, small buttons (Flag, Reject), no sub sections. The info panel's own glass (`Material::Panel`). The floating
///   EXIF panels COUNT AS A MEDIUM PANEL AND KEEP THEIR DARK GLASS (the owner, 16 November 2026: "wait though the floating info panel counts as medium panel but it does not need changing keeping it dark is fine"): the menus' glass
///   and their own look under the pointer, as before (`material`).
/// - A SMALL PANEL ("the corner pills are a smaller variant of medium panel (could be a new small panel category as they
///   use a different glass bend value) but mostly identical to medium panels"): the corner pills (`Material::Pills`: the
///   medium panel's glass with another rim).
/// - NOT NAMED by the owner: the menus, the tooltips and the toast (each keeps the glass an earlier decision gave it;
///   see `material`). The menus can take the big panels' glass instead, a trial behind Settings, DEVELOPER, "Menus'
///   glass" ([`MenuGlass`], [`Surface::material_with`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Big,
    BigExtension,
    Medium,
    Small,
    Unnamed,
}

impl Surface {
    /// Its kind in the owner's words (see [`Kind`]).
    pub(crate) fn kind(self) -> Kind {
        match self {
            Surface::Settings | Surface::Review | Surface::Events | Surface::Speed | Surface::FoldersPanel => Kind::Big,
            // A8 (S1): the dialogs.
            Surface::Confirm | Surface::RotReminder | Surface::Export | Surface::Welcome | Surface::AssocPrompt | Surface::UpdatePrompt | Surface::FontPicker | Surface::PresetDel | Surface::DisplayDel | Surface::About => Kind::Big,
            Surface::Sections | Surface::Jump | Surface::RollJump | Surface::Preview => Kind::BigExtension,
            // The info panel's "i" stub is its minimised form (the main session's reading). The floating EXIF panels count as
            // a medium panel (the owner, 16 November 2026), with their own glass (`material`).
            Surface::Info | Surface::InfoFull | Surface::InfoStub | Surface::FloatExif(_) => Kind::Medium,
            // A/B Compare's bar and its two name labels (the owner, 16 November 2026: "they are both small panels - make
            // the middle part same to the smaller ones"; "revert my old decision of making it always hovered; make sure
            // they are consistent"; "I already said consistency why they are still not having the right hover?").
            Surface::ZoomControls | Surface::ZoomNavigator | Surface::RightPill | Surface::CompareA | Surface::CompareB | Surface::CompareBar | Surface::ShapeRow => Kind::Small,
            // LGLASS (25 November 2026): the Library's five small surfaces over the roll, the bar in the owner's words "as the
            // corner pills" (15 November 2026), the floating heading and the note with it (their "B"), the reading line as
            // the floating heading's kind; each held at the medium panels' look under the pointer (LGLASS2, their rows in
            // `glass_registry::TABLE`).
            Surface::LibraryHeading | Surface::LibraryLine | Surface::LibraryNote | Surface::LibraryBar | Surface::LibraryLevels => Kind::Small,
            _ => Kind::Unnamed,
        }
    }

    /// The host paints a grouped row's own fallback while its marker is off.
    pub(crate) fn fallback_name(self) -> &'static str {
        if self == Self::ShapeRow { "the row's fallback" } else { "the legacy blur" }
    }

    pub(crate) fn material(self) -> Material {
        match self {
            // A SMALL PANEL (`Kind`): the corner pills' glass, A/B Compare's bar and labels with them (16 November 2026;
            // this replaces AB6, which held the bar at the floating EXIF panels' hovered glass), each with its thin rim
            // (`thin`) and its own look under the pointer (`glass_trial::d_scene`); the Library's five small surfaces over the
            // roll (LGLASS), held at the info panel's look under the pointer (LGLASS2, 26 November 2026: the owner's "use
            // the darkened glass (reuse the same glass for the hovered state of medium glass pieces like exif panel ...)").
            s if s.kind() == Kind::Small => Material::Pills,
            // A4: the tooltip, "like the corner pills" (LB8 A); A7: with the colour space's note and the preload meter's
            // tooltip (P5 B), ONE tooltip glass, whose text keeps 7 : 1 (the owner: "Also P5B should use 7:1").
            Surface::Tip | Surface::Note | Surface::MeterTip => Material::Tip,
            // The floating EXIF panels: a medium panel that keeps its dark glass, the menus' (the owner, 16 November 2026:
            // "wait though the floating info panel counts as medium panel but it does not need changing keeping it dark is fine"), with its own look under the pointer (`glass_trial::d_scene`), on Windows and on the Mac.
            Surface::FloatExif(_) => Material::Menu,
            // A MEDIUM PANEL (`Kind`): the info panel's own glass. Its full view too (the owner, 16 November 2026: "the
            // flag/reject has too low contrast here in this detailed view of exif panel, so dim it down to how much the
            // normal exif panel's hover is"), held at the normal view's look under the pointer (`glass_registry::Hover`).
            s if s.kind() == Kind::Medium => Material::Panel,
            // A7 batch 2 (Q7-G, the owner's pick; ruling A): A BIG PANEL (Settings, the Review panel, the notifications
            // panel; since 16 November 2026 the speed popup, the owner: "the speed panel was still using the old glass",
            // "speed panel opens up from the title bar so counts as big panel"; A8, the dialogs) and its EXTENSIONS (the two
            // jump lists' cards, the hover preview's frame: "extensions of big panels inherit their glass behavior"): the
            // 12 px frost darkened at ONE T for the panel, white text at 3 : 1, no fill.
            s if matches!(s.kind(), Kind::Big | Kind::BigExtension) => Material::BigPanel,
            _ => Material::Menu,
        }
    }

    /// Whether it is a menu (the menu kind, `MenuPanel`'s mounts in `docs/development/interface-kinds.md`: the photo menu
    /// and the Review tile's on `PhotoMenu`, the Language list, the Sort menu, the folder row's menu
    /// and the list behind its "…").
    pub(crate) fn is_menu(self) -> bool {
        matches!(
            self,
            Surface::PhotoMenu | Surface::TileMenu | Surface::LanguageList | Surface::SortMenu | Surface::RowMenu | Surface::RowList
        )
    }

    /// The lists of choices that are not menus but wear the menus' frosted glass at its step (the owner, 26 November
    /// 2026: "the font list and jump lists should use the menu glass too"): the export sheet's font list (the font
    /// picker's card) and the jump lists for Settings, Review and the Library. At the other two
    /// steps each keeps its own glass, the big panels'. Each already is a glass of its own (its own registry row, spot,
    /// tile, frost and keeping), so only its material changes.
    pub(crate) fn wears_menu_glass(self) -> bool {
        matches!(self, Surface::FontPicker | Surface::Sections | Surface::Jump | Surface::RollJump)
    }

    /// Its material with the menus' glass `menus` chosen: a menu takes the big panels' glass at
    /// [`MenuGlass::BigPanels`], and a menu or a list that wears the menus' glass ([`wears_menu_glass`](Self::wears_menu_glass))
    /// the menus' frosted glass at [`MenuGlass::MenuFrost`]; every other surface, and each at [`MenuGlass::Today`], its
    /// own ([`material`](Self::material)).
    pub(crate) fn material_with(self, menus: MenuGlass) -> Material {
        match menus {
            MenuGlass::BigPanels if self.is_menu() => Material::BigPanel,
            MenuGlass::MenuFrost if self.is_menu() || self.wears_menu_glass() => Material::MenuFrost,
            _ => self.material(),
        }
    }

    pub(crate) fn name(self) -> String {
        match self {
            Surface::FloatExif(i) => format!("exif{i}"),
            Surface::PhotoMenu => "photo-menu".into(),
            Surface::TileMenu => "tile-menu".into(),
            Surface::SortMenu => "sort-menu".into(),
            Surface::LanguageList => "language-list".into(),
            Surface::CompareBar => "compare-bar".into(),
            Surface::CompareA => "compare-a".into(),
            Surface::CompareB => "compare-b".into(),
            Surface::Toast => "toast".into(),
            Surface::InfoFull => "info-full".into(),
            Surface::Info => "info".into(),
            Surface::InfoStub => "info-stub".into(),
            Surface::RightPill => "right-pill".into(),
            Surface::ZoomControls => "zoom-controls".into(),
            Surface::ZoomNavigator => "zoom-navigator".into(),
            Surface::Settings => "settings".into(),
            Surface::Review => "review".into(),
            Surface::Events => "events".into(),
            Surface::Speed => "speed".into(),
            Surface::FoldersPanel => "folders-panel".into(),
            Surface::Sections => "sections".into(),
            Surface::Jump => "jump".into(),
            Surface::RollJump => "roll-jump".into(),
            Surface::RowMenu => "row-menu".into(),
            Surface::RowList => "row-list".into(),
            Surface::Preview => "preview".into(),
            Surface::Tip => "tooltip".into(),
            Surface::Note => "colour-note".into(),
            Surface::MeterTip => "meter-tip".into(),
            Surface::Confirm => "confirm".into(),
            Surface::RotReminder => "rotation-reminder".into(),
            Surface::Export => "export-sheet".into(),
            Surface::Welcome => "welcome".into(),
            Surface::AssocPrompt => "assoc-prompt".into(),
            Surface::UpdatePrompt => "update-prompt".into(),
            Surface::FontPicker => "font-picker".into(),
            Surface::PresetDel => "preset-delete".into(),
            Surface::DisplayDel => "display-forget".into(),
            Surface::About => "about".into(),
            Surface::LibraryHeading => "library-heading".into(),
            Surface::LibraryLine => "library-line".into(),
            Surface::LibraryNote => "library-note".into(),
            Surface::LibraryBar => "library-bar".into(),
            Surface::LibraryLevels => "library-levels".into(),
            Surface::ShapeRow => "shape-row".into(),
            Surface::Edge => "soft-edge".into(),
        }
    }

    /// Whether its glass has the thin rim (A/B Compare's pieces, the toast, the right pill, the tooltips, the colour-space
    /// note, the Library's five small surfaces over the roll and the title bar's row, whose pieces then take their own:
    /// `bar_glass`) or the panels' 11 px.
    pub(crate) fn thin(self) -> bool {
        matches!(
            self,
            Surface::CompareBar | Surface::CompareA | Surface::CompareB | Surface::Toast | Surface::RightPill | Surface::Tip | Surface::Note | Surface::MeterTip | Surface::ShapeRow
                | Surface::LibraryHeading | Surface::LibraryLine | Surface::LibraryNote | Surface::LibraryBar | Surface::LibraryLevels
        )
    }
}

/// The materials of the real backdrop (brief 5, A1): the menus' (frost x2 and the darker glass: 7 to 1 on
/// the adaptive darkened glass, 15 % of the light through on the fixed one, dim 7 on the older Tint steps;
/// the floating EXIF panels too)
/// and the pills' thin glass (A/B Compare's bar and labels: the small panels, since 16 November 2026).
/// Lane G, G2: the panels' own glass (the scene
/// model's material for its panels: the rows' glass, exactly the pills' parameters with the panels' rim).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Material {
    Menu,
    Pills,
    Panel,
    /// A7 (16 November 2026; the owner, of the tooltips' glass, P5 B: "Also P5B should use 7:1"): THE TOOLTIPS' GLASS.
    /// The corner pills' glass (their frost, tint, bend, shadow and thin rim: LB8 A, "Glass, like the corner pills")
    /// darkened to the menus' step of the same rule instead of the pills': on the adaptive darkened glass white text
    /// keeps 7 to 1 over the brightest part under it (`glass::MENU_RATIO`), on the fixed one 15 % of the light through,
    /// on the older Tint steps dim 7. The menus' own three values, not a new number (`Materials::of`).
    Tip,
    /// A7 batch 2 (Q7-G; the owner: "Q7-G looks interesting", then "K2b already assumed using Q7-G as the base
    /// material so it is settled"): THE BIG PANELS' GLASS. The corner pills' rule on a heavy frost: the picture under
    /// the panel frosted by 12 logical px (`falcon_gpu::panel_glass`, made before the glass, which reads it as its stage:
    /// its own frost NONE), darkened at one T for the whole panel so white text keeps 3 : 1 over the frost's brightest
    /// 24 px (the pills' adaptive passes and ratio, measured on the frosted picture), no fill and nothing under the
    /// pointer; the bent rim, the lit edge, the white line and the shadow as built. Its blocks: `PanelGlass::blocks`.
    BigPanel,
    /// LGLASS3 (26 November 2026; the owner's pick for the menus: "frost 5 px at 5 : 1"): THE MENUS' FROSTED GLASS. The
    /// big panels' way with two values of its own: the frost made first is 5 logical px (`panel_glass::MENU_FROST`), and
    /// white text keeps 5 : 1 (`glass::MENU_FROST_RATIO`; on the fixed darkened glass `glass::MENU_FROST_TRANSMISSION`,
    /// on the older Tint steps `ceiling_for(5)`). The menus' third step of Settings, DEVELOPER, "Menus' glass".
    MenuFrost,
}

impl Material {
    /// The frost made before the glass, logical px (the big panels' way), or None (the glass frosts what it reads
    /// itself, or nothing).
    pub(crate) fn frost_first(self) -> Option<f32> {
        match self {
            Material::BigPanel => Some(panel_glass::PANEL_FROST),
            Material::MenuFrost => Some(panel_glass::MENU_FROST),
            _ => None,
        }
    }
}

/// Both materials' parameters for this frame (from the trial's rows), the pills' with their thin rim, and the menus'
/// glass chosen (Settings, DEVELOPER, "Menus' glass").
#[derive(Clone, Copy, Debug)]
pub(crate) struct Materials {
    pub menu: GlassParams,
    pub pills: GlassParams,
    pub pill_rim: glass::ShapeRim,
    pub menus: MenuGlass,
}

/// SETTINGS, DEVELOPER, "MENUS' GLASS" (26 November 2026; a trial for the owner: "I want to try the big panel's glass for
/// the menus for better readability (it is not just contrast, also the complexity of content behind the text)"; then, of
/// the options shown, "frost 5 px at 5 : 1", and "also remember this applies to all dropdown or context menus, like the
/// sorting list, but not non-menu items as this is only tuned for menus; it should be default on", and "the font list
/// and jump lists should use the menu glass too"): which glass every menu ([`Surface::is_menu`]) draws with in the new
/// glass, and, at the default step, the lists that wear the menus' glass ([`Surface::wears_menu_glass`]). Saved as `Settings::menu_glass_way`; the window's
/// `menu-glass-way`, read by the glass planner in each frame, so a change applies to the next menu opened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MenuGlass {
    /// 0, "Today": the menus' glass ([`Material::Menu`]); the font list and the jump lists their big panels' glass.
    Today,
    /// 1, "Big panels' glass": Settings' glass ([`Material::BigPanel`]: the 12 px frost made before the glass, one
    /// darkening for the whole menu, white text at 3 : 1, the big panels' rim, lit edge, line and shadow); the menu's
    /// contents, rows and inks as they are.
    BigPanels,
    /// 2, "5 px, 5 : 1" (the main session's label; LGLASS3, the owner's pick "frost 5 px at 5 : 1"), THE DEFAULT (the
    /// owner: "it should be default on"): the menus' frosted glass ([`Material::MenuFrost`]: the big panels' way with the
    /// frost made first at 5 px and white text at 5 : 1) on every menu and on the lists that wear the menus' glass
    /// ([`Surface::wears_menu_glass`]); their contents, rows and inks as they are.
    #[default]
    MenuFrost,
}

impl MenuGlass {
    /// The saved value's choice (0 "Today", 1 "Big panels' glass"; 2, and anything else, the default: the menus' frosted
    /// glass).
    pub(crate) fn of_way(way: i32) -> Self {
        match way {
            0 => MenuGlass::Today,
            1 => MenuGlass::BigPanels,
            _ => MenuGlass::MenuFrost,
        }
    }

    /// The window's choice this frame (`menu-glass-way`).
    pub(crate) fn of(app: &crate::ui::MainWindow) -> Self {
        Self::of_way(app.get_menu_glass_way())
    }
}

impl Materials {
    /// These parameters with the menus' glass `menus`.
    pub(crate) fn with_menus(self, menus: MenuGlass) -> Self {
        Materials { menus, ..self }
    }

    pub(crate) fn of(&self, m: Material) -> GlassParams {
        match m {
            Material::Menu => self.menu,
            // The panels' glass is the rows' glass (`params_for`), as the pills' is; only the rim differs,
            // and the rim is the surface's (`Surface::thin`).
            Material::Pills | Material::Panel => self.pills,
            // A7: the pills' glass at the menus' step of the darkening (all three of its forms: the adaptive
            // contrast, the fixed transmission, the older dim-first ceiling).
            Material::Tip => GlassParams {
                contrast: self.menu.contrast,
                transmission: self.menu.transmission,
                ceiling: self.menu.ceiling,
                ..self.pills
            },
            // A7 batch 2: the pills' glass and rule, its frost made beforehand (the 12 px frost is the picture it reads).
            Material::BigPanel => GlassParams { frost: glass::Frost::None, hover_look: glass::HoverLook::None, ..self.pills },
            // LGLASS3: the big panels' glass (its 5 px frost made beforehand) at 5 : 1 in all three forms of the
            // darkening (the adaptive contrast where the trial's row is adaptive, the fixed transmission, the older
            // dim-first ceiling).
            Material::MenuFrost => GlassParams {
                contrast: if self.pills.contrast > 0.0 { glass::MENU_FROST_RATIO as f32 } else { 0.0 },
                transmission: glass::MENU_FROST_TRANSMISSION,
                ceiling: glass::ceiling_for(glass::MENU_FROST_RATIO),
                ..self.of(Material::BigPanel)
            },
        }
    }

    /// The widest frost kernel either material uses (the tiles' margin).
    fn rows(&self) -> usize {
        [self.menu, self.pills]
            .iter()
            .filter(|p| p.frost == glass::Frost::TwoWay)
            .map(|p| glass::twoway_radius(p.twoway_sigma_device()))
            .max()
            .unwrap_or(0)
    }
}

/// A7 batch 2 (K2b): one big panel's blocks as the window pushes them (window logical px).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BigBlocks {
    pub surf: Surface,
    pub rects: Vec<[f32; 4]>,
    /// The list's view the blocks are cut to.
    pub view: [f32; 4],
    pub radius: f32,
}

// ── The test switch `FALCON_PANEL_KEEP=0` ─────────────────────────────────────────────────────────────────────────────
/// Job 5 (18 November 2026). `FALCON_PANEL_KEEP=0` (a test instrument like `FALCON_FRAME_LATENCY`, not a setting): a big
/// panel's glass is made whole in every frame, as before (nothing kept, nothing compared), so the owner's laptop can
/// measure the same session with and without keeping. Any other value, or none, keeps it.
pub(crate) fn keep_switch_of(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

/// The boot line for the switch (None when the variable is not set).
pub(crate) fn keep_boot_line(value: Option<&str>) -> Option<String> {
    let v = value?;
    Some(if keep_switch_of(Some(v)) {
        format!("boot: FALCON_PANEL_KEEP={v:?} is not a value this switch knows (only \"0\"); a big panel's glass is kept while nothing beneath it changes")
    } else {
        "boot: FALCON_PANEL_KEEP=0 — a big panel's glass is made whole in every frame, nothing kept (a test switch)".to_string()
    })
}

/// The switch, read once (the first call logs its boot line): whether a big panel's glass is kept.
pub(crate) fn panel_keep() -> bool {
    static KEEP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *KEEP.get_or_init(|| {
        let v = std::env::var("FALCON_PANEL_KEEP").ok();
        if let Some(line) = keep_boot_line(v.as_deref()) {
            crate::support::log_event(&line);
        }
        keep_switch_of(v.as_deref())
    })
}

/// One surface as the window pushes it this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DSurface {
    pub surf: Surface,
    /// Its rectangle in window logical px.
    pub rect: [f32; 4],
    /// Its corner radius, logical px.
    pub radius: f32,
    /// How far it is under the pointer (0..1; SNAP and LIFT only, 0 otherwise).
    pub hover: f32,
    /// Stage 5d: the darker patch under up to two buttons on it (the rule: the owner's "C" of 16 November 2026 (a soft shoulder on brightness, `glass.wgsl` `backing`), after they found the old ceiling flattening the picture "like the 1st gen glass"). None = no patch.
    pub backing: Option<Backing>,
    /// Lane H, H5: the part of it an opaque surface drawn over its glass covers (window logical px; the hover
    /// preview's photo box). Its glass is drawn only round it ([`glass::GlassHole`]). None = the whole shape.
    pub hole: Option<[f32; 4]>,
    /// A9 (version 1): the white light under the info panel's armed row, as the scene model draws it, in window
    /// logical px (its rectangle, corner radius and softness). None = no light.
    pub light: Option<glass::GlassLight>,
}

/// The darker patch under up to two buttons on a surface (A9: the rule is the owner's "C"; stage 5d: A/B Compare's Fit and
/// Center; lane G: the opened panel's Flag and Reject in A/B Compare, as the scene model draws them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Backing {
    /// The buttons' rectangles in window logical px (one of no size = no fill under it).
    pub rects: [[f32; 4]; 2],
    /// Their corner radius, logical px.
    pub radius: f32,
    /// The grey level each fill brings the glass down to.
    pub level: [f32; 2],
}

/// Stage 5d: the darker patch's level under a button on the real backdrop: the one the owner chose for A/B Compare's
/// Fit and Center (0.30), the same as the left pill's zoom button. Its rule: the owner's "C" of 16 November 2026 (a soft shoulder on brightness, `glass.wgsl` `backing`), after they found the old ceiling flattening the picture "like the 1st gen glass".
pub(crate) const BACKING_LEVEL: f32 = crate::glass_trial::ZOOM_BACKING_V;

/// One surface's place this frame.
#[derive(Clone, Debug)]
pub(crate) struct Tile {
    pub surf: Surface,
    /// The shape in window device px, as pushed.
    pub shape: GlassShape,
    /// Bodies in a grouped tile. In that case `shape` bounds them all, including their gaps.
    pub pieces: Vec<GlassShape>,
    /// Its canvas tile (canvas px) and where the tile's top-left lies in the window (device px).
    pub canvas: [u32; 4],
    pub org: [i32; 2],
    /// Its material, with per-piece values in draw order. A single shape uses slot zero.
    pub params: GlassParams,
    /// Which material that is ([`Surface::material_with`] this frame): the hook draws the tile by it (a big panel's frost
    /// first, its keeping, its blocks), so a menu on the big panels' glass is drawn as Settings is.
    pub material: Material,
    /// Lane H, H5: its hole in window device px, as pushed (the shape's space).
    pub hole: Option<glass::GlassHole>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PlanError {
    /// More surfaces than one draw can hold: every surface falls back for this frame.
    TooMany(usize),
    /// The canvas must grow to this size first (no pipeline is rebuilt).
    Grow((u32, u32)),
    /// A frost wider than the renderer takes (beyond about 590 % display scaling).
    FrostTooWide,
}

/// Lays this frame's surfaces out on the canvas (pure: no GPU), with no places kept (see [`plan_in`]).
/// The tiles keep the order given. (The window plans with [`plan_in`]; the tests use both.)
#[cfg(test)]
pub(crate) fn plan(surfaces: &[DSurface], scale: f32, m: &Materials, canvas: (u32, u32)) -> Result<Vec<Tile>, PlanError> {
    plan_in(surfaces, scale, m, canvas, &Reserve::default())
}

/// Lays this frame's surfaces out on the canvas (pure: no GPU). The tiles keep the order given (the paint
/// order); where each lies on the canvas does not depend on it.
///
/// REVIEW-G4 finding 1 (closing step, 13 November 2026): first into the places the canvas keeps for the
/// usual worst state ([`reserve`], the list the canvas is sized from), so any frame no bigger than that
/// state fits the canvas made at turn-on, whatever order its surfaces paint in and however much shorter
/// than the worst each is. A frame beyond it (more surfaces open at once) is packed in rows, tallest
/// first, over the whole canvas, and grows the canvas when even that does not fit, as before.
pub(crate) fn plan_in(surfaces: &[DSurface], scale: f32, m: &Materials, canvas: (u32, u32), reserve: &Reserve) -> Result<Vec<Tile>, PlanError> {
    if surfaces.is_empty() {
        return Ok(Vec::new());
    }
    let rows = m.rows();
    if rows / 2 > glass::MAX_PAIRS {
        return Err(PlanError::FrostTooWide);
    }
    if surfaces.len() > glass::MAX_SHAPES {
        return Err(PlanError::TooMany(surfaces.len()));
    }
    let shapes: Vec<GlassShape> = surfaces.iter().map(|s| shape_of(s, scale)).collect();
    let sizes: Vec<(u32, u32)> = shapes.iter().map(|s| tile_size(s, scale, rows)).collect();
    // 1. The kept places, and what the worst state's packing left free, cut to this canvas.
    let mut free: Vec<[u32; 4]> = reserve
        .rects
        .iter()
        .filter(|r| r[0] < canvas.0 && r[1] < canvas.1)
        .map(|r| [r[0], r[1], r[2].min(canvas.0 - r[0]), r[3].min(canvas.1 - r[1])])
        .collect();
    let at = match pack(&sizes, &mut free) {
        Some(at) => at,
        None => {
            // 2. Beyond the usual worst state: rows over the whole canvas, tallest first.
            let order = pack_order(&sizes);
            let sorted: Vec<GlassShape> = order.iter().map(|&i| shapes[i]).collect();
            let lay = match glass::layout(&sorted, scale, [0.0, 0.0], canvas, rows) {
                Ok(l) => l,
                Err(glass::LayoutError::TooManyShapes(n)) => return Err(PlanError::TooMany(n)),
                Err(glass::LayoutError::CanvasTooSmall { needed }) => return Err(PlanError::Grow(needed)),
                Err(glass::LayoutError::FrostTooWide(_)) => return Err(PlanError::FrostTooWide),
            };
            let mut at = vec![[0u32; 2]; shapes.len()];
            for (k, &i) in order.iter().enumerate() {
                at[i] = [lay[k].canvas[0], lay[k].canvas[1]];
            }
            at
        }
    };
    Ok(surfaces
        .iter()
        .zip(shapes)
        .zip(at)
        .map(|((s, shape), at)| {
            let l = glass::place(&shape, scale, [0.0, 0.0], at, rows);
            let material = s.surf.material_with(m.menus);
            let mut params = m.of(material);
            params.hover = [0.0; glass::MAX_SHAPES];
            // A7 batch 2: the big panels' glass has no look under the pointer (Q7-G: no fill); nor has the menus' frosted glass.
            params.hover[0] = if material.frost_first().is_some() { 0.0 } else { s.hover.clamp(0.0, 1.0) };
            params.rims = [glass::ShapeRim::default(); glass::MAX_SHAPES];
            if s.surf.thin() {
                params.rims[0] = m.pill_rim;
            }
            params.lights = [glass::GlassLight::default(); glass::MAX_SHAPES];
            if let Some(l) = s.light {
                // In the shape's own space (window device px); the hook moves it with the shape.
                params.lights[0] = glass::GlassLight { x: l.x * scale, y: l.y * scale, w: l.w * scale, h: l.h * scale, radius: l.radius * scale, sigma: l.sigma * scale, strength: l.strength };
            }
            params.backings = [glass::GlassBacking::default(); glass::MAX_SHAPES];
            if let Some(b) = s.backing {
                // In the shape's own space (window device px); the hook moves them with the shape.
                params.backings[0] = glass::GlassBacking {
                    rects: b.rects.map(|r| r.map(|v| v * scale)),
                    v: b.level,
                    radius: b.radius * scale,
                    cap: glass::BACKING_CAP,
                };
            }
            params.scrim_skip = 0;
            let hole = s.hole.map(|h| glass::GlassHole { x: h[0] * scale, y: h[1] * scale, w: h[2] * scale, h: h[3] * scale });
            Tile { surf: s.surf, shape, pieces: Vec::new(), canvas: l.canvas, org: l.canvas_org, params, material, hole }
        })
        .collect())
}

fn shape_of(s: &DSurface, scale: f32) -> GlassShape {
    GlassShape { x: s.rect[0] * scale, y: s.rect[1] * scale, w: s.rect[2] * scale, h: s.rect[3] * scale, radius: s.radius * scale }
}

/// A shape's canvas tile (w, h), canvas px: exactly what [`glass::place`] gives it.
fn tile_size(s: &GlassShape, scale: f32, rows: usize) -> (u32, u32) {
    let c = glass::place(s, scale, [0.0, 0.0], [0, 0], rows).canvas;
    (c[2], c[3])
}

/// The packing order: tallest tile first, then widest; equal tiles keep the order given.
fn pack_order(sizes: &[(u32, u32)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(sizes[i].1), std::cmp::Reverse(sizes[i].0)));
    order
}

/// Packs tiles (w, h) into the free rectangles `[x, y, w, h]` (canvas px), in [`pack_order`]: each into
/// the smallest free rectangle that holds it, at its top-left corner; the rectangle's rest is split in
/// two (the strip to the tile's right, as tall as the tile, and everything below it), with the packing's
/// gutter kept between tiles. Returns each tile's corner in the order given, or None when one finds no
/// room (`free` is then partly used).
fn pack(sizes: &[(u32, u32)], free: &mut Vec<[u32; 4]>) -> Option<Vec<[u32; 2]>> {
    let g = glass::GUTTER;
    let mut at = vec![[0u32; 2]; sizes.len()];
    for i in pack_order(sizes) {
        let (w, h) = sizes[i];
        let k = (0..free.len())
            .filter(|&k| free[k][2] >= w && free[k][3] >= h)
            .min_by_key(|&k| free[k][2] as u64 * free[k][3] as u64)?;
        let r = free.swap_remove(k);
        at[i] = [r[0], r[1]];
        if r[2] > w + g {
            free.push([r[0] + w + g, r[1], r[2] - w - g, h]);
        }
        if r[3] > h + g {
            free.push([r[0], r[1] + h + g, r[2], r[3] - h - g]);
        }
    }
    Some(at)
}

/// A free rectangle's height when it runs to the canvas's foot, however tall the canvas is.
const OPEN: u32 = u32::MAX / 4;

/// The usual worst state at this window size, window device px. Lane G (G2, G4) and REVIEW-G4 finding 1:
/// one menu (420 px) and one floating EXIF panel (308 px), each as tall as the window; A/B Compare's bar
/// (640 x 34) and two labels (240 x 34); the right pill extended with a long name (760 x 34); the Review
/// panel (500 px, as tall as the window; Settings, 360 px wide, closes it and opens in its place); the
/// notifications panel (360 x 440), which can be up with either. Lane H: beside the Review panel its jump
/// list's card, or beside Settings its section list ([`SIDE_LIST_W`], as tall as the window: the card grows
/// with the Dock zoom); the speed popup (440 px, shorter than the window) opens only in the big panel's place.
/// One device pixel more each way: a surface on a fractional pixel takes
/// one more than one on a whole pixel.
fn worst_state(win: (f32, f32), scale: f32) -> [GlassShape; 9] {
    let s = |w: f32, h: f32| GlassShape { x: 0.0, y: 0.0, w: w * scale + 1.0, h: h * scale + 1.0, radius: 0.0 };
    let tall = win.1.max(120.0);
    [
        s(420.0, tall),
        s(308.0, tall),
        s(640.0, 34.0),
        s(240.0, 34.0),
        s(240.0, 34.0),
        s(760.0, 34.0),
        s(500.0, tall),
        s(360.0, 440.0f32.min(tall)),
        s(SIDE_LIST_W, tall),
    ]
}

/// Lane H: the place kept beside the big panel for its jump list (logical px wide). The Review list's card is
/// three entry pitches wide, `2 x 1.5 x (pitch - 6) + 18`; the pitch is the track divided by the entries, and
/// in the 64-entry tier it has no upper bound, so the card passes this place only on a track over 3413 px (a
/// window about 3600 logical px tall, e.g. a 4K screen turned portrait at 100 %). Settings' section list is as
/// wide as its longest caption plus 38 px (English: see the rig's
/// `the_section_list_fits_the_place_kept_for_a_jump_list`). A wider list (that tall window, a long
/// translation) is still planned: it takes another free place, or beyond the kept places a frame packs in
/// rows over the whole canvas, growing it once if it must.
pub(crate) const SIDE_LIST_W: f32 = 160.0;

/// The places the canvas keeps for the usual worst state ([`worst_state`] packed by [`pack`]): its tiles
/// and the rectangles its packing left free, canvas px (a height of [`OPEN`] runs to the canvas's foot).
#[derive(Clone, Debug, Default)]
pub(crate) struct Reserve {
    rects: Vec<[u32; 4]>,
    /// The canvas the worst state needs.
    size: (u32, u32),
}

/// The canvas width is chosen among every 64 px step from the widest tile to [`MAX_PACK_W`]. REVIEW-H finding 1:
/// a canvas no taller than [`FLAT_WINDOWS`] windows wins unless a taller one is at least [`TALL_SAVING`] smaller
/// (areas as made, rounded to 64 px each way); among each kind the smallest area wins, then the shorter long
/// side. (Smallest area alone picked canvases two to three windows tall to save 0 to 5 %: they narrow the rows
/// later frames pack into and pass a device's texture limit sooner.) Remembered for the last window size, scale
/// and frost, so a frame does not pack it again.
pub(crate) fn reserve(win: (f32, f32), scale: f32, rows: usize) -> Reserve {
    /// (window width and height, scale: their bits; the frost's rows) and the reserve made for them.
    type Last = Option<((u32, u32, u32, usize), Reserve)>;
    thread_local! {
        static LAST: RefCell<Last> = const { RefCell::new(None) };
    }
    let key = (win.0.to_bits(), win.1.to_bits(), scale.to_bits(), rows);
    if let Some(r) = LAST.with(|l| l.borrow().as_ref().filter(|(k, _)| *k == key).map(|(_, r)| r.clone())) {
        return r;
    }
    let sizes: Vec<(u32, u32)> = worst_state(win, scale).iter().map(|s| tile_size(s, scale, rows)).collect();
    let round = |v: u32| v.div_ceil(64) * 64;
    let first = round(sizes.iter().map(|t| t.0).max().unwrap_or(0).max(1));
    let flat_h = (win.1.max(120.0) * scale * FLAT_WINDOWS) as u64;
    type Ranked = Option<((u64, u32), Reserve)>;
    let (mut flat, mut any): (Ranked, Ranked) = (None, None);
    for width in (first..=first.max(MAX_PACK_W)).step_by(64) {
        let r = reserve_at(&sizes, width);
        let c = (round(r.size.0) as u64, round(r.size.1) as u64);
        let rank = (c.0 * c.1, c.0.max(c.1) as u32);
        if c.1 <= flat_h && flat.as_ref().is_none_or(|(b, _)| rank < *b) {
            flat = Some((rank, r.clone()));
        }
        if any.as_ref().is_none_or(|(b, _)| rank < *b) {
            any = Some((rank, r));
        }
    }
    let r = match (flat, any) {
        (Some(f), Some(a)) if (a.0 .0 as f64) > f.0 .0 as f64 * (1.0 - TALL_SAVING) => f.1,
        (_, a) => a.expect("at least one width is tried").1,
    };
    LAST.with(|l| *l.borrow_mut() = Some((key, r.clone())));
    r
}

/// REVIEW-H finding 1: how tall (in windows, device px) a turn-on canvas may be and still count as "about one
/// window tall", and how much smaller (a share of its area) a taller canvas must be to win over it ([`reserve`]).
pub(crate) const FLAT_WINDOWS: f32 = 1.5;
pub(crate) const TALL_SAVING: f64 = 0.10;

/// The widest canvas [`reserve`] packs to (an adapter allows at least 8192).
const MAX_PACK_W: u32 = 4096;

fn reserve_at(sizes: &[(u32, u32)], width: u32) -> Reserve {
    let mut free = vec![[0, 0, width, OPEN]];
    let at = pack(sizes, &mut free).expect("an open canvas as wide as the widest tile holds every tile");
    let size = at.iter().zip(sizes).fold((0, 0), |(w, h), (a, t)| (w.max(a[0] + t.0), h.max(a[1] + t.1)));
    let mut rects: Vec<[u32; 4]> = at.iter().zip(sizes).map(|(a, t)| [a[0], a[1], t.0, t.1]).collect();
    rects.extend(free);
    Reserve { rects, size }
}

/// Where the renderer draws a tile's `Image`, and the shape in that frame: the shape moved by the whole
/// device pixels between the planned tile and the rectangle Slint actually used (the renderer is the
/// authority on placement; the pushed rectangle on size). None when Slint drew it at another size.
pub(crate) fn shape_in_frame(t: &Tile, rect: [f32; 4]) -> Option<GlassShape> {
    if (rect[2] - t.canvas[2] as f32).abs() > 1.0 || (rect[3] - t.canvas[3] as f32).abs() > 1.0 {
        return None;
    }
    let dx = (rect[0] - t.org[0] as f32).round();
    let dy = (rect[1] - t.org[1] as f32).round();
    Some(GlassShape { x: t.shape.x + dx, y: t.shape.y + dy, ..t.shape })
}

/// Lane H, H5: the tile's hole for the shape as Slint drew it: moved with the shape, by the same whole device
/// pixels [`shape_in_frame`] moved it.
pub(crate) fn hole_in_frame(t: &Tile, shape: &GlassShape) -> Option<glass::GlassHole> {
    let (dx, dy) = (shape.x - t.shape.x, shape.y - t.shape.y);
    t.hole.map(|h| glass::GlassHole { x: h.x + dx, y: h.y + dy, ..h })
}

/// The canvas a frame grows to when its plan does not fit ([`PlanError::Grow`]): what the packing needs,
/// and never less than the usual worst state's canvas (`usual`, from [`sizes_for`]), each way rounded up to
/// 64 px. The window grows the canvas to this and plans the same frame again (`glass_trial`'s
/// `frame_backdrop`): the first hover preview, which the turn-on canvas does not hold (lane H, H5).
pub(crate) fn grown_canvas(needed: (u32, u32), usual: (u32, u32)) -> (u32, u32) {
    (needed.0.max(usual.0).div_ceil(64) * 64, needed.1.max(usual.1).div_ceil(64) * 64)
}

/// Stage 5d: the tile's material for the shape as Slint drew it: the buttons' fills move with the shape
/// (they are in the shape's own space), by the same whole device pixels [`shape_in_frame`] moved it.
pub(crate) fn params_in_frame(t: &Tile, shape: &GlassShape) -> GlassParams {
    let mut p = t.params;
    let (dx, dy) = (shape.x - t.shape.x, shape.y - t.shape.y);
    for r in &mut p.backings[0].rects {
        r[0] += dx;
        r[1] += dy;
    }
    p.lights[0].x += dx;
    p.lights[0].y += dy;
    p
}

/// The canvas for the usual worst state at this window size ([`worst_state`], packed as [`reserve`] keeps
/// it, so the window-tall shapes stand side by side where the width allows); it grows (a new texture, the
/// same pipelines) when more are open at once. The frost targets hold the largest single tile.
pub(crate) fn sizes_for(win: (f32, f32), scale: f32, rows: usize) -> ((u32, u32), (u32, u32)) {
    let worst = worst_state(win, scale);
    let c = reserve(win, scale, rows).size;
    let m = glass::tile_margin(scale, rows) as f32;
    // The frost targets hold any ONE tile of the list: its widest and its tallest (REVIEW-5A finding 3).
    // (Less the list's extra pixel: the `+ 2.0` below already allows for it, so they are as before.)
    let w = worst.iter().map(|t| t.w - 1.0).fold(0.0f32, f32::max);
    let h = worst.iter().map(|t| t.h - 1.0).fold(0.0f32, f32::max);
    let atlas = ((w + 2.0 * m + 2.0).ceil() as u32, (h + 2.0 * m + 2.0).ceil() as u32);
    let round = |v: u32| v.div_ceil(64) * 64;
    ((round(c.0), round(c.1)), (round(atlas.0), round(atlas.1)))
}

/// The glass log (18 November 2026, "the glass log times every part"): a GPU timestamp of this frame, by its set: the
/// backdrop's marks (`D`, the glass passes and the bands' passes, as before), the parts' set (`P`, below), or the end of
/// the UI renderer's `k`th flush of the frame (`UiFlushEnd(k)`, from the glass log's source in the vendored renderer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QRef {
    D(u32),
    P(u32),
    UiFlushEnd(u32),
}

/// What a [`Span`] bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// A big panel's 12 px frost (its pyramid's first pass's start to its last pass's end).
    PanelFrost,
    /// A kept big panel's comparison of the frame beneath with the last frame's (its one pass; job 5).
    PanelCompare,
    /// A big panel's list fade: from the end of its glass's last pass (so the copy of the glass rows is in it) to the
    /// end of the fade's pass.
    PanelFade,
    /// A big panel's blocks: the composite's pass's start to the blocks' draw's end (their 24 px frost and the five
    /// measuring passes between).
    PanelBlocks,
    /// The whole of the hook's encoder for a big panel but its first command, the copy out of the frame: its first
    /// pass's start (the comparison's when the panel is kept, else the frost's) to the encoder's last pass's end.
    PanelEncoder,
    /// That copy, where a flush of the UI renderer went before it in the same submit: that flush's last pass's end to
    /// the encoder's first pass's start (the copy, and the frame's change into a copy source).
    PanelCopy,
    /// A band's copy out of the frame, likewise: the flush's last pass's end to the band's first pass's start.
    BandCopy,
    /// C2, the title bar's brightness measure: its six passes, in the top band's encoder.
    C2Measure,
    /// C2's overlay pass (its own submit, before the frame).
    C2Overlay,
    /// The composer's pass of the side band's picture (when the side band is drawn again), and of the show edge's.
    SideCompose,
    ShowCompose,
}

/// A part of the frame's GPU work, from one timestamp to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub part: Part,
    pub begin: QRef,
    pub end: QRef,
}

/// What one frame of the real backdrop did, for the log and for the fallbacks.
#[derive(Clone, Debug, Default)]
pub(crate) struct FrameReport {
    /// (surface, main-thread µs of its marker: the decision, the flush, the glass and the submit,
    /// whether the renderer flushed first, its GPU query index when stamped).
    pub drawn: Vec<(Surface, f32, bool, Option<u32>)>,
    /// The drawn markers' main-thread µs summed over the frame, split: the renderer's flush of what was
    /// drawn before them (moved work: the frame's final flush would do it otherwise), building the glass
    /// (the hook's `encode`), and the `queue.submit`s. The rest of the total is the decisions.
    pub split_us: [f32; 3],
    /// Surfaces that failed in this frame, with the log line (they fall back from the next frame on).
    pub failed: Vec<(Surface, String)>,
    /// The frost targets grew in this frame (a surface bigger than the ones prepared for).
    pub atlas_grew: Option<(u32, u32)>,
    /// Lane H, H5: the frame copy grew in this frame (a read bigger than any before: the first hover preview).
    pub copy_grew: Option<(u32, u32)>,
    /// A3c: the soft edge's band markers drawn (main-thread µs, whether the renderer flushed first, the flush's
    /// µs, their GPU query index when stamped), in paint order.
    pub edge: Vec<(f32, bool, f32, Option<u32>)>,
    /// A3c: the soft edge's side band's GPU query index this frame, when stamped.
    pub edge_side_q: Option<u32>,
    /// Fix 1 of the new look's review: the bottom show edge's, likewise (drawn before the frame, as the side band).
    pub edge_show_q: Option<u32>,
    /// The glass log: this frame's parts (a frame copy only where a flush bounds it), and how many of the parts' set's
    /// timestamps were handed out.
    pub spans: Vec<Span>,
    pub parts_n: u32,
    /// Job 5, the glass log's detail: of the kept big panels' frames whose flags came back in this frame (copied while
    /// the detail is on, read a frame or more later), how many took the kept path, and how many there were.
    pub kept: (u32, u32),
}

/// Job 5, the glass log's detail only: each kept big panel's flag, copied after its encoder into a small buffer of a
/// pool (16 frames' flags a buffer, one buffer a frame, at most four) and read once it has come back: a measurement
/// for the log, never a decision (the passes read the flag on the graphics card). A frame finding no free buffer
/// copies nothing. Once the device is lost ([`device_lost`]) the pool is dropped unread and nothing more is copied:
/// a lost device's buffers are destroyed by wgpu-core (its first poll with the queue empty), and reading one whose
/// map had already succeeded panics (the review of the second laptop build, panel-kept F1).
#[derive(Default)]
struct FlagLog {
    pool: Vec<FlagBuf>,
    /// The buffer this frame copies into.
    cur: Option<usize>,
    /// The device was lost: nothing is copied or read any more.
    lost: bool,
}

/// The app's lost-device latch (`gpu_lost`, born in `main()` and held by `window_render`'s cells, raised by the device-lost callback, which fires inside the
/// very wgpu call that lost the device), handed over once at rendering setup ([`note_lost_latch`]). Read, never set,
/// here: no device call.
static LOST: std::sync::OnceLock<Arc<AtomicBool>> = std::sync::OnceLock::new();

/// Rendering setup: the latch the glass reads to know the device is lost (the first call wins).
pub(crate) fn note_lost_latch(latch: Arc<AtomicBool>) {
    let _ = LOST.set(latch);
}

/// The device is lost (the app's latch is raised). False before the latch is handed over (tests, the Mac's glass off).
fn device_lost() -> bool {
    LOST.get().is_some_and(|l| l.load(Ordering::Relaxed))
}

struct FlagBuf {
    buf: wgpu::Buffer,
    /// 0 free, 1 being mapped, 2 mapped, 3 refused.
    state: Arc<AtomicU8>,
    n: u32,
}

/// The flags a buffer holds (one per 256 bytes: a copy's offset).
const FLAGS_PER_BUF: u32 = 16;
const FLAG_BUFS: usize = 4;

impl FlagLog {
    /// Records the copy of `flag` into this frame's buffer at its next place; true when recorded (count it with
    /// [`copied`](Self::copied) once the commands are handed over).
    fn copy(&mut self, device: &wgpu::Device, enc: &mut wgpu::CommandEncoder, flag: &wgpu::Texture) -> bool {
        if self.lost {
            return false;
        }
        if self.cur.is_none() {
            self.cur = match self.pool.iter().position(|b| b.state.load(Ordering::Acquire) == 0) {
                Some(i) => Some(i),
                None if self.pool.len() < FLAG_BUFS => {
                    let buf = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("falcon-panel-flag-log"),
                        size: u64::from(FLAGS_PER_BUF) * 256,
                        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                        mapped_at_creation: false,
                    });
                    self.pool.push(FlagBuf { buf, state: Arc::new(AtomicU8::new(0)), n: 0 });
                    Some(self.pool.len() - 1)
                }
                None => None,
            };
            if let Some(i) = self.cur {
                self.pool[i].n = 0;
            }
        }
        let Some(b) = self.cur.map(|i| &self.pool[i]) else { return false };
        if b.n >= FLAGS_PER_BUF {
            return false;
        }
        enc.copy_texture_to_buffer(
            flag.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &b.buf, layout: wgpu::TexelCopyBufferLayout { offset: u64::from(b.n) * 256, bytes_per_row: None, rows_per_image: None } },
            wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        );
        true
    }

    /// The copy recorded last was handed over.
    fn copied(&mut self) {
        if let Some(i) = self.cur {
            self.pool[i].n += 1;
        }
    }

    /// At the frame's end: this frame's buffer goes to be read; the buffers that came back are read (kept, of).
    /// `lost`: the device is lost; the pool is dropped unread (dropping a buffer unmaps it without an error), and from
    /// then on nothing is copied or read.
    fn end_frame(&mut self, lost: bool) -> (u32, u32) {
        if lost || self.lost {
            self.lost = true;
            self.cur = None;
            self.pool.clear();
            return (0, 0);
        }
        let mut out = (0, 0);
        for b in &mut self.pool {
            match b.state.load(Ordering::Acquire) {
                2 => {
                    {
                        let data = b.buf.slice(..u64::from(b.n) * 256).get_mapped_range();
                        out.0 += (0..b.n as usize).filter(|k| data[k * 256] == 0).count() as u32;
                        out.1 += b.n;
                    }
                    b.buf.unmap();
                    b.state.store(0, Ordering::Release);
                }
                3 => b.state.store(0, Ordering::Release),
                _ => {}
            }
        }
        if let Some(i) = self.cur.take() {
            let b = &self.pool[i];
            if b.n > 0 {
                b.state.store(1, Ordering::Release);
                let s = b.state.clone();
                b.buf.slice(..u64::from(b.n) * 256).map_async(wgpu::MapMode::Read, move |r| s.store(if r.is_ok() { 2 } else { 3 }, Ordering::Release));
            }
        }
        out
    }
}

/// How long a surface shows the legacy blur after a transient failure before its glass is re-armed, and
/// how many re-arms a surface gets in a session (REVIEW-5A finding 5, the main session's decision: a
/// window resize or a move between screens must not cost a panel its glass until restart).
pub(crate) const HOLD: Duration = Duration::from_millis(1000);
pub(crate) const MAX_REARMS: u8 = 3;

struct Fallback {
    surf: Surface,
    sticky: bool,
    held_until: Option<Instant>,
    rearms: u8,
}

/// Which surfaces show the legacy blur instead of their glass, and until when.
#[derive(Default)]
pub(crate) struct Fallbacks {
    list: Vec<Fallback>,
}

impl Fallbacks {
    /// A surface failed. `structural`: the cause cannot go away by itself (its glass in a Slint layer).
    /// Returns the log line.
    pub(crate) fn fail(&mut self, surf: Surface, why: &str, structural: bool, now: Instant) -> String {
        let i = match self.list.iter().position(|f| f.surf == surf) {
            Some(i) => i,
            None => {
                self.list.push(Fallback { surf, sticky: false, held_until: None, rearms: 0 });
                self.list.len() - 1
            }
        };
        let f = &mut self.list[i];
        if structural || f.rearms >= MAX_REARMS {
            f.sticky = true;
            f.held_until = None;
            format!("{} falls back to {} for this session: {why}", surf.name(), surf.fallback_name())
        } else {
            f.held_until = Some(now + HOLD);
            format!(
                "{} falls back to {} for {} ms (re-arm {} of {MAX_REARMS}): {why}",
                surf.name(),
                surf.fallback_name(),
                HOLD.as_millis(),
                f.rearms + 1
            )
        }
    }

    /// Whether a surface shows the legacy blur now.
    pub(crate) fn blocked(&self, surf: Surface, now: Instant) -> bool {
        self.list.iter().any(|f| f.surf == surf && (f.sticky || f.held_until.is_some_and(|t| now < t)))
    }

    /// Surfaces whose hold has ended get their glass back: one log line each.
    pub(crate) fn rearm(&mut self, now: Instant) -> Vec<String> {
        let mut lines = Vec::new();
        for f in &mut self.list {
            if !f.sticky && f.held_until.is_some_and(|t| now >= t) {
                f.held_until = None;
                f.rearms += 1;
                lines.push(format!("new glass: {} has its glass again (re-arm {} of {MAX_REARMS})", f.surf.name(), f.rearms));
            }
        }
        lines
    }
}

struct State {
    renderer: GlassRenderer,
    tiles: Vec<Tile>,
    /// The tile the last `reads` accepted and its shape in the frame.
    pending: Option<(usize, GlassShape)>,
    stamp: Option<(wgpu::QuerySet, u32, u32)>,
    stamped: Vec<(Surface, u32)>,
    /// (surface, why, structural)
    failed_now: Vec<(Surface, String, bool)>,
    atlas_grew: Option<(u32, u32)>,
    copy_grew: Option<(u32, u32)>,
    /// Surfaces whose glass lay wholly outside the frame this frame (nothing to draw, no failure).
    outside: Vec<Surface>,
    /// A3c: the soft edge (made the first frame the edge is on; kept while the glass is), the canvases'
    /// parts its band images showed this frame (to tell their marker stats from the glass's), and their
    /// GPU query indices.
    edge: Option<EdgeGpu>,
    edge_calls: Vec<[i32; 4]>,
    edge_stamped: Vec<([i32; 4], u32)>,
    edge_side_q: Option<u32>,
    edge_show_q: Option<u32>,
    /// A7 (P2 C): the big panels' list fades this frame, (surface, the fade's rectangle in window device px), the pass
    /// and the texture it writes (taken the first frame a fade is asked for, `first_use::take_fade`: the one made ahead,
    /// else made then; never a marker).
    fades: Vec<(Surface, [i32; 4])>,
    /// B4 (19 November 2026): the big panels' list TOP edges shown this frame, likewise (written in the same pass as the
    /// panel's bottom edge, into its band `top_fade_band`; a panel whose top edge is not shown has none here).
    top_fades: Vec<(Surface, [i32; 4])>,
    fade: Option<falcon_gpu::list_fade::ListFade>,
    fade_tex: Option<wgpu::Texture>,
    /// A7 batch 2: the big panels' frost and blocks (made with the backdrop), and this frame's blocks per panel (frame
    /// device px, as the window pushed them).
    panel: PanelGlass,
    blocks: Vec<(Surface, PanelBlocks)>,
    /// Job 5 (18 November 2026): a big panel's glass is kept while nothing beneath it changes (`keep`; off: today's
    /// path, every frame made whole from the window's one set). What each big surface keeps, while it is drawn: a
    /// surface not drawn in a frame gives it back at that frame's end (`kept_drawn`: the surfaces drawn this frame).
    keep: bool,
    kept: Vec<(Surface, PanelKept)>,
    kept_drawn: Vec<Surface>,
    /// The glass log (18 November 2026): the parts' timestamp set this frame (set, next free index, capacity), the parts
    /// recorded, and the frame copies a flush may bound ((the marker's source clip, which, the UI flush that would
    /// precede it, the encoder's first timestamp): kept at the frame's end only if the renderer did flush first).
    parts: Option<(wgpu::QuerySet, u32, u32)>,
    spans: Vec<Span>,
    copies: Vec<([i32; 4], Part, u32, QRef)>,
    /// Job 5: the kept panels' flags for the glass log's detail.
    flag_log: FlagLog,
    /// The glass log's detail is on: the soft edge says why its side band is drawn again (`EdgeGpu::explain`).
    explain: bool,
    /// LGLASS (25 November 2026): the eased darkness's host part: each eased surface's slot, steps and snaps, and the
    /// engine's residuals read back (`ease`).
    ease: ease::Ease,
}

/// The first index of the parts' set handed out: 0 and 1 never are, so a pass whose stamps sit at its base + 2 (C2's
/// overlay, a big panel's blocks) can be given any index.
pub(crate) const FIRST_PART: u32 = 2;

/// The glass log: `n` timestamps of the parts' set, when it has them. They are taken just before the passes that
/// write them and given back ([`give_back`]) at once when those passes did not run, or their commands are not
/// submitted, so every index from [`FIRST_PART`] to the next free one is written in the frame: Vulkan's resolve WAITS
/// for each query it copies (wgpu-hal's `copy_query_results`), and one never written could hold the GPU.
fn take_parts(st: &mut State, n: u32) -> Option<(wgpu::QuerySet, u32)> {
    let (set, next, cap) = st.parts.as_mut()?;
    if *next + n > *cap {
        return None;
    }
    let at = *next;
    *next += n;
    Some((set.clone(), at))
}

/// The glass log: gives back every index of the parts' set from `at` on (taken last, so nothing after it is lost).
fn give_back(st: &mut State, at: u32) {
    if let Some((_, next, _)) = st.parts.as_mut() {
        *next = (*next).min(at.max(FIRST_PART));
    }
}

/// A7 (P2 C): THE FADE TEXTURE. One band of rows per big panel's list edge: first the bottom edges (Settings, the
/// Review panel, the notifications panel, the Folders panel's tree, in that order: `fade_band`), then (B4, 19 November
/// 2026) their top edges in the same order (`top_fade_band`); each as wide as any list and as tall as its fade at up to 450 % display scaling
/// (A7 batch 2, the architect's ruling B: 56 px on the glass panels, as the picked pictures drew it; it was 28).
pub(crate) const FADE_W: u32 = 2048;
pub(crate) const FADE_BAND_H: u32 = 256;
/// The fade texture's bands: four bottom edges, four top edges.
pub(crate) const FADE_BANDS: u32 = 8;
/// The fade texture's size (`first_use` makes it ahead of the first panel with a list).
pub(crate) const FADE_TEXTURE: (u32, u32) = (FADE_W, FADE_BANDS * FADE_BAND_H);

/// A7 (P2 C): the band of the fade texture a panel's list fade is written to.
pub(crate) fn fade_band(s: Surface) -> Option<u32> {
    match s {
        Surface::Settings => Some(0),
        Surface::Review => Some(1),
        Surface::Events => Some(2),
        Surface::FoldersPanel => Some(3),
        _ => None,
    }
}

/// B4 (19 November 2026; the owner: "use a soft falloff for the top too"): the band a panel's list TOP edge is written
/// to, four bands after its bottom edge's (`ListTopFadeGlass` reads `(band + 4) * 256`).
pub(crate) fn top_fade_band(s: Surface) -> Option<u32> {
    fade_band(s).map(|b| b + 4)
}

/// A7 (P2 C): where a list fade's rows lie in the canvas: the fade's rectangle (window device px, as the window pushed
/// it) taken into the tile the panel's glass was drawn into (canvas corner `at`, size `tile`, window corner `org`). The
/// panel and its list move together, so a whole-pixel move Slint made (`shape_in_frame`) cancels out. None when the
/// rows do not lie wholly inside the tile, or do not fit a band of the fade texture.
pub(crate) fn fade_src(at: [u32; 2], tile: [u32; 4], org: [i32; 2], f: [i32; 4]) -> Option<[u32; 4]> {
    let (cx, cy) = (at[0] as i32 + f[0] - org[0], at[1] as i32 + f[1] - org[1]);
    if f[2] <= 0 || f[3] <= 0 || cx < at[0] as i32 || cy < at[1] as i32 {
        return None;
    }
    let (w, h) = (f[2] as u32, f[3] as u32);
    if cx as u32 + w > at[0] + tile[2] || cy as u32 + h > at[1] + tile[3] || w > FADE_W || h > FADE_BAND_H {
        return None;
    }
    Some([cx as u32, cy as u32, w, h])
}

/// What the window must be given after [`Backdrop::edge_begin`]: the new `Image` for the bands' canvas, the side band's
/// and the bottom show edge's, each when it is a new texture this frame (an empty image: let go); A7 batch 2: and C2's
/// overlay under the stage's controls, likewise.
pub(crate) type EdgeImages = (Option<slint::Image>, Option<slint::Image>, Option<slint::Image>, Option<slint::Image>);

/// The real backdrop's renderer and hook. Dropping it unregisters the hook.
pub(crate) struct Backdrop {
    st: Rc<RefCell<State>>,
    image: slint::Image,
    fallbacks: Fallbacks,
    /// (surface, cause) pairs already said in the log, for causes said once.
    said: Vec<(Surface, &'static str)>,
}

impl Backdrop {
    /// Builds everything both materials draw with (pipelines on the shared kit, the canvas, the frost
    /// targets, the frame copy in the window's format when known, the bind groups) and registers the
    /// hook with the canvas as the only marker.
    pub(crate) fn new(kit: Rc<GlassKit>, canvas: (u32, u32), atlas: (u32, u32), m: &Materials) -> Result<Backdrop, String> {
        Self::new_with(kit, canvas, atlas, m, panel_keep())
    }

    /// [`new`](Self::new), with a big panel's glass kept while nothing beneath it changes (`keep`) or made whole in
    /// every frame.
    pub(crate) fn new_with(kit: Rc<GlassKit>, canvas: (u32, u32), atlas: (u32, u32), m: &Materials, keep: bool) -> Result<Backdrop, String> {
        let mut renderer = GlassRenderer::with_kit(kit, canvas.0, canvas.1).map_err(|e| format!("{e:#}"))?;
        renderer.set_atlas_size(atlas.0, atlas.1);
        Self::warm(&mut renderer, m);
        let mut panel = if keep { PanelGlass::with_keeping(renderer.kit()) } else { PanelGlass::new(renderer.kit().device()) };
        if keep {
            // Job 5: the big panels' gated glass pipelines too.
            renderer.kit().prepare_gated(&m.of(Material::BigPanel));
        }
        panel.prepare(renderer.canvas_texture().format());
        let image = slint::Image::try_from(renderer.canvas_texture().clone()).map_err(|e| format!("Slint refused the backdrop canvas: {e}"))?;
        let st = Rc::new(RefCell::new(State {
            renderer,
            tiles: Vec::new(),
            pending: None,
            stamp: None,
            stamped: Vec::new(),
            failed_now: Vec::new(),
            atlas_grew: None,
            copy_grew: None,
            outside: Vec::new(),
            edge: None,
            edge_calls: Vec::new(),
            edge_stamped: Vec::new(),
            edge_side_q: None,
            edge_show_q: None,
            fades: Vec::new(),
            top_fades: Vec::new(),
            fade: None,
            fade_tex: None,
            panel,
            blocks: Vec::new(),
            keep,
            kept: Vec::new(),
            kept_drawn: Vec::new(),
            parts: None,
            spans: Vec::new(),
            copies: Vec::new(),
            flag_log: FlagLog::default(),
            explain: false,
            ease: ease::Ease::default(),
        }));
        register(&st);
        Ok(Backdrop { st, image, fallbacks: Fallbacks::default(), said: Vec::new() })
    }

    fn warm(renderer: &mut GlassRenderer, m: &Materials) {
        // A7 batch 2: the big panels' glass too (its frost NONE pipeline and its measuring passes), and the menus' frosted
        // glass (LGLASS3: the same pipelines, other numbers).
        let (big, menu_frost) = (m.of(Material::BigPanel), m.of(Material::MenuFrost));
        for p in [&m.menu, &m.pills, &big, &menu_frost] {
            renderer.prepare(p);
        }
        if let Some(format) = backdrop::frame_format() {
            renderer.prepare_backdrop(format);
            for p in [&m.menu, &m.pills] {
                renderer.prepare_backdrop_binds(p);
            }
        }
    }

    /// A7 batch 2 (K2b): this frame's blocks of each big panel, (surface, the blocks' rectangles, the list's view, the
    /// blocks' corner radius; window logical px) at `scale`.
    pub(crate) fn set_blocks(&self, blocks: &[BigBlocks], scale: f32) {
        let mut st = self.st.borrow_mut();
        st.blocks = blocks
            .iter()
            .map(|b| {
                let d = |r: &[f32; 4]| r.map(|v| v * scale);
                let c = b.view;
                (
                    b.surf,
                    PanelBlocks {
                        rects: b.rects.iter().map(d).collect(),
                        clip: [c[0] * scale, c[1] * scale, (c[0] + c[2]) * scale, (c[1] + c[3]) * scale],
                        radius: b.radius * scale,
                    },
                )
            })
            .collect();
    }

    /// The canvas as the surfaces' `Image` source.
    pub(crate) fn image(&self) -> slint::Image {
        self.image.clone()
    }

    pub(crate) fn canvas_size(&self) -> (u32, u32) {
        self.st.borrow().renderer.canvas_size()
    }

    /// A bigger canvas and frost targets (never a pipeline), prepared again for both materials; the
    /// hook is registered with the new canvas. Returns the new image.
    pub(crate) fn grow(&mut self, canvas: (u32, u32), atlas: (u32, u32), m: &Materials) -> Result<slint::Image, String> {
        {
            let mut st = self.st.borrow_mut();
            let (cw, ch) = st.renderer.canvas_size();
            if canvas.0 > cw || canvas.1 > ch {
                st.renderer.resize_canvas(canvas.0.max(cw), canvas.1.max(ch)).map_err(|e| format!("{e:#}"))?;
                // The big panels' glass lets go of the old canvas now, not when a big panel draws again.
                let State { panel, kept, .. } = &mut *st;
                panel.forget_canvas(kept.iter_mut().map(|(_, k)| k));
            }
            let (aw, ah) = st.renderer.atlas_size();
            // Unchanged sizes keep the frost targets and bind groups (`set_atlas_size` returns early).
            st.renderer.set_atlas_size(atlas.0.max(aw), atlas.1.max(ah));
            Self::warm(&mut st.renderer, m);
            self.image = slint::Image::try_from(st.renderer.canvas_texture().clone()).map_err(|e| format!("Slint refused the backdrop canvas: {e}"))?;
        }
        register(&self.st);
        Ok(self.image.clone())
    }

    /// Whether a surface shows the legacy blur now (see [`Fallbacks`]).
    pub(crate) fn blocked(&self, s: Surface, now: Instant) -> bool {
        self.fallbacks.blocked(s, now)
    }

    /// A3c: a failure outside the render (the soft edge's side band, its canvases): falls back as one inside it
    /// would. Returns the log line.
    pub(crate) fn fail(&mut self, s: Surface, why: &str, structural: bool, now: Instant) -> String {
        self.fallbacks.fail(s, why, structural, now)
    }

    /// Re-arms the surfaces whose hold ended; the log lines.
    pub(crate) fn rearm(&mut self, now: Instant) -> Vec<String> {
        self.fallbacks.rearm(now)
    }

    /// True the first time a (surface, cause) pair is asked about this session.
    pub(crate) fn say_once(&mut self, s: Surface, cause: &'static str) -> bool {
        if self.said.contains(&(s, cause)) {
            return false;
        }
        self.said.push((s, cause));
        true
    }

    /// A7 (P2 C): this frame's list fades, (surface, rectangle in window logical px) at `scale`; returns the fade
    /// texture's `Image` when the backdrop took it in this call (the window must show it). The texture, its pass and
    /// the pass's pipeline are taken the first time a fade is asked for and kept while the backdrop is: the ones made
    /// ahead after the window's first picture (`first_use`, LAG4), or made here when that has not happened yet.
    pub(crate) fn set_fades(&self, fades: &[(Surface, [f32; 4])], scale: f32) -> Option<slint::Image> {
        let mut st = self.st.borrow_mut();
        st.fades = fades
            .iter()
            .filter(|(s, _)| fade_band(*s).is_some())
            .map(|(s, r)| {
                let d = |v: f32| (v * scale).round() as i32;
                (*s, [d(r[0]), d(r[1]), d(r[2]), d(r[3])])
            })
            .collect();
        if st.fades.is_empty() || st.fade_tex.is_some() {
            return None;
        }
        let device = st.renderer.kit().device().clone();
        let crate::first_use::Fade { pass, texture } = crate::first_use::take_fade(&device, FADE_TEXTURE.0, FADE_TEXTURE.1);
        st.fade = Some(pass);
        st.fade_tex = Some(texture.clone());
        slint::Image::try_from(texture).ok()
    }

    /// B4 (19 November 2026): this frame's list TOP edges that show, (surface, rectangle in window logical px) at
    /// `scale`, rounded as [`set_fades`](Self::set_fades) rounds. Each is written in the same pass as its panel's bottom
    /// edge, into the texture `set_fades` made (none is written before it is made).
    pub(crate) fn set_top_fades(&self, tops: &[(Surface, [f32; 4])], scale: f32) {
        let d = |v: f32| (v * scale).round() as i32;
        self.st.borrow_mut().top_fades =
            tops.iter().filter(|(s, _)| top_fade_band(*s).is_some()).map(|(s, r)| (*s, [d(r[0]), d(r[1]), d(r[2]), d(r[3])])).collect();
    }

    /// The render passes and frame copies recorded so far by the surfaces' glass and by the big panels' (the glass
    /// quality's pass counts: take the difference round a frame; the rows' only).
    #[cfg(test)]
    pub(crate) fn recorded(&self) -> (glass::Recorded, glass::Recorded) {
        let st = self.st.borrow();
        (st.renderer.recorded(), st.panel.recorded())
    }

    /// Before rendering: this frame's tiles, and the timestamp set (and its first index and capacity)
    /// the markers may write, when the device has timestamps; the glass log (18 November 2026): and the parts' set
    /// (likewise), while the log's detail is on.
    pub(crate) fn begin_frame(&self, tiles: Vec<Tile>, stamp: Option<(wgpu::QuerySet, u32, u32)>, parts: Option<(wgpu::QuerySet, u32, u32)>) {
        let mut st = self.st.borrow_mut();
        st.tiles = tiles;
        // LGLASS: each eased surface's request for this frame (its slot, its two steps, whether it takes its target at
        // once), on the adaptive darkened glass only (no other glass measures a darkness to ease).
        let now = Instant::now();
        let State { tiles, ease, .. } = &mut *st;
        ease.begin();
        for t in tiles.iter_mut().filter(|t| t.params.adaptive()) {
            t.params.ease[0] = ease.request(t.surf, now, t.params.scale);
        }
        st.pending = None;
        st.stamp = stamp;
        st.parts = parts.map(|(s, next, cap)| (s, next.max(FIRST_PART), cap));
        st.spans.clear();
        st.copies.clear();
        st.stamped.clear();
        st.failed_now.clear();
        st.atlas_grew = None;
        st.copy_grew = None;
        st.outside.clear();
        st.edge_calls.clear();
        st.edge_stamped.clear();
        st.edge_side_q = None;
        st.edge_show_q = None;
        st.kept_drawn.clear();
        let _ = backdrop::take_marker_stats();
    }

    // ── A3c: the soft edge (`soft_edge_wire`), on the same hook ──
    /// Before rendering: this frame's soft edge (None = off this frame). Makes the edge's GPU objects the first
    /// time it is on. Returns the new `Image` for the bands' canvas, for the side band's and for the bottom show
    /// edge's when one is a new texture this frame (the window must show it); a new bands' canvas is registered as a
    /// marker here.
    #[allow(clippy::too_many_arguments, reason = "the frame's layout, what lies under the bands, the tone's photo, the step and the clock: each read once a frame by the edge")]
    pub(crate) fn edge_begin(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: Option<soft_edge_wire::Layout>,
        under: Option<soft_edge_wire::UnderKey>,
        tone: Option<soft_edge_wire::ToneScene>,
        work: soft_edge_wire::EdgeWork,
        now: Instant,
    ) -> Result<EdgeImages, String> {
        let (canvas, side, show, c2, reregister) = {
            let mut st = self.st.borrow_mut();
            if layout.is_none() && st.edge.is_none() {
                return Ok((None, None, None, None));
            }
            // W2 (the review's window check): made inside a validation scope; a device that cannot make its passes
            // gives an error here, and no edge, rather than passes that fail on every later frame.
            if st.edge.is_none() {
                st.edge = Some(EdgeGpu::try_new(device, queue)?);
            }
            // The glass log: C2's overlay pass (written at its stamps' base + 2), drawn in `begin_frame`; given back
            // when it did not run.
            let ov = if layout.is_some() { take_parts(&mut st, 2) } else { None };
            let ov_at = ov.as_ref().map(|(_, a)| *a);
            let explain = st.explain;
            let e = st.edge.as_mut().expect("made above");
            e.set_c2_stamps(ov.map(|(s, a)| (s, a - 2)));
            e.explain = explain;
            e.set_tone_scene(tone); // B4: the photo the stage shows, for the tone
            e.set_work(work); // SOFTEDGE: the glass quality's step as the edge draws it
            let changed = e.begin_frame(layout, under, now);
            e.set_c2_stamps(None);
            let ran = e.frame.c2_overlay_drawn && e.frame.failed.is_empty();
            match (ov_at, ran) {
                (Some(a), true) => st.spans.push(Span { part: Part::C2Overlay, begin: QRef::P(a), end: QRef::P(a + 1) }),
                (Some(a), false) => give_back(&mut st, a),
                (None, _) => {}
            }
            let reregister = changed.canvas.is_some();
            let img = |t: Option<wgpu::Texture>| -> Result<Option<slint::Image>, String> {
                t.map(|t| slint::Image::try_from(t).map_err(|e| format!("Slint refused the soft edge's canvas: {e}"))).transpose()
            };
            // A3e: a side canvas let go is cleared from the window too (an empty image), so nothing keeps it alive.
            // A canvas of its own let go is cleared from the window too (Fix 1: the bottom show edge's, likewise).
            let own = |c: Option<Option<wgpu::Texture>>| -> Result<Option<slint::Image>, String> {
                Ok(match c {
                    Some(Some(t)) => img(Some(t))?,
                    Some(None) => Some(slint::Image::default()),
                    None => None,
                })
            };
            (img(changed.canvas)?, own(changed.side)?, own(changed.show)?, own(changed.c2)?, reregister)
        };
        if reregister {
            register(&self.st);
        }
        Ok((canvas, side, show, c2))
    }

    /// Before rendering, after [`edge_begin`](Self::edge_begin): the side band drawn from `scene` when it
    /// changed. Ok(true) when drawn now.
    pub(crate) fn edge_draw_side(&mut self, scene: &soft_edge_wire::SideScene) -> Result<bool, String> {
        let mut st = self.st.borrow_mut();
        let stamp = match &st.stamp {
            Some((set, next, cap)) if *next + 2 <= *cap => Some((set.clone(), *next)),
            _ => None,
        };
        // The glass log: the composer's pass of the side band's picture.
        let compose = if st.edge.is_some() { take_parts(&mut st, 2) } else { None };
        let compose_at = compose.as_ref().map(|(_, at)| *at);
        let Some(e) = st.edge.as_mut() else { return Ok(false) };
        e.set_compose_stamps(compose);
        let drawn = e.draw_side(scene, stamp.as_ref().map(|(s, n)| (s, *n)));
        e.set_compose_stamps(None);
        match (drawn.as_ref().is_ok_and(|d| *d), compose_at) {
            (true, Some(at)) => st.spans.push(Span { part: Part::SideCompose, begin: QRef::P(at), end: QRef::P(at + 1) }),
            (false, Some(at)) => give_back(&mut st, at),
            (_, None) => {}
        }
        let drawn = drawn?;
        if drawn {
            if let Some((_, n)) = stamp {
                st.edge_side_q = Some(n);
                if let Some((_, next, _)) = st.stamp.as_mut() {
                    *next += 2;
                }
            }
        }
        Ok(drawn)
    }

    /// Fix 1 of the new look's review: before rendering, after [`edge_draw_side`](Self::edge_draw_side): the bottom
    /// show edge drawn from `scene` when it changed. Ok(true) when drawn now.
    pub(crate) fn edge_draw_show(&mut self, scene: &soft_edge_wire::ShowScene) -> Result<bool, String> {
        let mut st = self.st.borrow_mut();
        let stamp = match &st.stamp {
            Some((set, next, cap)) if *next + 2 <= *cap => Some((set.clone(), *next)),
            _ => None,
        };
        // The glass log: the composer's pass of the show edge's picture.
        let compose = if st.edge.is_some() { take_parts(&mut st, 2) } else { None };
        let compose_at = compose.as_ref().map(|(_, at)| *at);
        let Some(e) = st.edge.as_mut() else { return Ok(false) };
        e.set_compose_stamps(compose);
        let drawn = e.draw_show(scene, stamp.as_ref().map(|(s, n)| (s, *n)));
        e.set_compose_stamps(None);
        match (drawn.as_ref().is_ok_and(|d| *d), compose_at) {
            (true, Some(at)) => st.spans.push(Span { part: Part::ShowCompose, begin: QRef::P(at), end: QRef::P(at + 1) }),
            (false, Some(at)) => give_back(&mut st, at),
            (_, None) => {}
        }
        let drawn = drawn?;
        if drawn {
            if let Some((_, n)) = stamp {
                st.edge_show_q = Some(n);
                if let Some((_, next, _)) = st.stamp.as_mut() {
                    *next += 2;
                }
            }
        }
        Ok(drawn)
    }

    /// The glass log (18 November 2026): whether the log's detail is on (the soft edge then says why its side band is drawn
    /// again); set before [`edge_begin`](Self::edge_begin).
    pub(crate) fn set_explain(&self, on: bool) {
        self.st.borrow_mut().explain = on;
    }

    /// What the soft edge did this frame (after rendering).
    pub(crate) fn edge_frame(&self) -> Option<soft_edge_wire::EdgeFrame> {
        self.st.borrow().edge.as_ref().map(|e| e.frame.clone())
    }

    /// After rendering: the bands' means go to be read back.
    pub(crate) fn edge_end(&mut self) {
        if let Some(e) = self.st.borrow_mut().edge.as_mut() {
            e.end_frame();
        }
    }

    /// Collects completed means. A moving tone or a newly free slot for an owed mean needs a frame.
    /// `polled`: the device was polled in this tick already.
    pub(crate) fn edge_collect(&mut self, polled: bool) -> bool {
        self.st.borrow_mut().edge.as_mut().is_some_and(|e| e.collect(polled))
    }

    /// This frame wants a read-back slot (the edge not made yet: yes).
    pub(crate) fn edge_wants_read(&self, under: &soft_edge_wire::UnderKey) -> bool {
        self.st.borrow().edge.as_ref().is_none_or(|e| e.wants_read(under))
    }

    /// A tone is still easing (ask for another frame).
    pub(crate) fn edge_easing(&self) -> bool {
        self.st.borrow().edge.as_ref().is_some_and(|e| e.easing())
    }

    /// LGLASS: the eased surfaces' completed reads taken (the tick; `polled`: the device was polled in this tick
    /// already). True when one drawn in the last frame is still easing: the caller asks for a frame.
    pub(crate) fn ease_collect(&mut self, polled: bool) -> bool {
        let mut st = self.st.borrow_mut();
        let State { renderer, ease, .. } = &mut *st;
        ease.collect(renderer.kit().device(), polled)
    }

    /// LGLASS: after a frame, whether the eased surfaces ask for the next one: one drawn in it is still easing by the last
    /// read, or a read that may show a new movement is still on its way back (`ease::Ease::asks_next`).
    pub(crate) fn ease_asks_next(&self) -> bool {
        self.st.borrow_mut().ease.asks_next()
    }

    /// LGLASS: the next frame is no change under the eased surfaces (`ease::Ease::no_change`).
    pub(crate) fn ease_no_change(&self) {
        self.st.borrow_mut().ease.no_change();
    }

    /// After rendering: what each marker did; a planned surface whose marker was drawn without the
    /// hook (the frame could not be read) or declined fails, and falls back from the next frame on.
    pub(crate) fn end_frame(&mut self, now: Instant) -> FrameReport {
        let stats = backdrop::take_marker_stats();
        let mut st = self.st.borrow_mut();
        let mut failed: Vec<(Surface, String, bool)> = std::mem::take(&mut st.failed_now);
        let mut report = FrameReport { atlas_grew: st.atlas_grew.take(), copy_grew: st.copy_grew.take(), ..Default::default() };
        report.edge_side_q = st.edge_side_q;
        report.edge_show_q = st.edge_show_q;
        // The glass log: the parts, and each frame copy that a flush of the renderer went just before (in its submit).
        report.spans = std::mem::take(&mut st.spans);
        report.parts_n = st.parts.as_ref().map_or(0, |(_, next, _)| *next);
        report.kept = st.flag_log.end_frame(device_lost());
        for (clip, part, k, first) in std::mem::take(&mut st.copies) {
            if stats.iter().any(|s| s.source_clip == clip && s.flushed && s.encoded) {
                report.spans.push(Span { part, begin: QRef::UiFlushEnd(k), end: first });
            }
        }
        // A3c: the soft edge's own failures this frame (a band that could not be drawn turns the edge off).
        if let Some(e) = st.edge.as_ref() {
            for (why, structural) in &e.frame.failed {
                if !failed.iter().any(|(s, _, _)| *s == Surface::Edge) {
                    failed.push((Surface::Edge, why.clone(), *structural));
                }
            }
        }
        for MarkerStat { source_clip, flushed, in_layer, encoded, micros, flush_micros, build_micros, submit_micros } in stats {
            // A3c: a band image of the soft edge (its own record says why, when it was not drawn).
            if st.edge_calls.contains(&source_clip) && !st.tiles.iter().any(|t| clip_of(t) == source_clip) {
                if encoded {
                    let q = st.edge_stamped.iter().find(|(c, _)| *c == source_clip).map(|(_, q)| *q);
                    report.edge.push((micros, flushed, flush_micros, q));
                } else if !failed.iter().any(|(s, _, _)| *s == Surface::Edge) {
                    let why = if in_layer { "a band lies inside a Slint layer (it would go stale)" } else { "a band could not be drawn" };
                    failed.push((Surface::Edge, why.into(), in_layer));
                }
                continue;
            }
            let Some(t) = st.tiles.iter().find(|t| clip_of(t) == source_clip) else { continue };
            let surf = t.surf;
            if encoded {
                let q = st.stamped.iter().find(|(s, _)| *s == surf).map(|(_, q)| *q);
                report.drawn.push((surf, micros, flushed, q));
                for (sum, part) in report.split_us.iter_mut().zip([flush_micros, build_micros, submit_micros]) {
                    *sum += part;
                }
            } else if !failed.iter().any(|(s, _, _)| *s == surf) && !st.outside.contains(&surf) {
                if in_layer {
                    failed.push((surf, "its glass lies inside a Slint layer (it would go stale)".into(), true));
                } else {
                    failed.push((surf, "the frame could not be read".into(), false));
                }
            }
        }
        st.tiles.clear();
        // LGLASS: this frame's residuals mapped (its markers are submitted), when an eased surface was drawn.
        st.ease.end();
        // Job 5: a big surface not drawn in this frame gives back what it kept.
        let drawn = std::mem::take(&mut st.kept_drawn);
        let State { kept, panel, .. } = &mut *st;
        kept.retain(|(s, k)| {
            let keep = drawn.contains(s);
            if !keep {
                panel.forget(k);
            }
            keep
        });
        drop(st);
        for (s, why, structural) in failed {
            let line = self.fallbacks.fail(s, &why, structural, now);
            report.failed.push((s, line));
        }
        report
    }
}

/// Job 5, the tests: what a surface keeps (whether its last key forced the full path, its textures' bytes and sizes).
#[cfg(test)]
pub(crate) type KeptInfo = (bool, u64, [(u32, u32); 5]);

/// The rows that drive the hook as the renderer does (`glass_trial`'s, the glass log's parts on a real device).
#[cfg(test)]
impl Backdrop {
    /// The hook at a marker, as the renderer calls it: `reads`, then `encode`; the commands when it made any.
    pub(crate) fn drive_marker(&self, req: &BackdropRequest<'_>) -> Option<wgpu::CommandBuffer> {
        let mut hook = Hook { st: self.st.clone() };
        hook.reads(req)?;
        hook.encode(req)
    }

    /// The surfaces' canvas (their markers' texture), and the soft edge's bands' canvas once made.
    pub(crate) fn canvas_texture(&self) -> wgpu::Texture {
        self.st.borrow().renderer.canvas_texture().clone()
    }

    #[cfg(windows)] // read only by the Windows glass-trial rows
    pub(crate) fn edge_canvas(&self) -> Option<wgpu::Texture> {
        self.st.borrow().edge.as_ref().and_then(|e| e.canvas_texture().cloned())
    }

    /// The big panels' fade texture, once made.
    pub(crate) fn fade_texture(&self) -> Option<wgpu::Texture> {
        self.st.borrow().fade_tex.clone()
    }

    /// Job 5: the gate's flag (keeping on), and what a surface keeps: whether its last frame's key forced the full path,
    /// its textures' memory and sizes.
    pub(crate) fn panel_flag(&self) -> Option<wgpu::Texture> {
        self.st.borrow().panel.gate().map(|g| g.flag().clone())
    }

    pub(crate) fn kept_of(&self, s: Surface) -> Option<KeptInfo> {
        self.st.borrow().kept.iter().find(|(k, _)| *k == s).map(|(_, k)| (k.forced(), k.bytes(), k.sizes()))
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        backdrop::clear_backdrop_hook();
    }
}

fn register(st: &Rc<RefCell<State>>) {
    let mut markers = vec![st.borrow().renderer.canvas_texture().clone()];
    // A3c: the soft edge's bands' canvas, once made, is a marker of the same hook.
    if let Some(t) = st.borrow().edge.as_ref().and_then(|e| e.canvas_texture().cloned()) {
        markers.push(t);
    }
    backdrop::set_backdrop_hook(markers, Box::new(Hook { st: st.clone() }));
}

/// A3c: whether the renderer reached one of the soft edge's band images.
/// A7 batch 2 (K2b): tile `i`'s blocks this frame, moved with its shape by the whole device pixels Slint moved it
/// (`shape_in_frame`); None when the panel has none.
fn big_blocks(st: &State, i: usize, shape: &GlassShape) -> Option<PanelBlocks> {
    let t = &st.tiles[i];
    let b = st.blocks.iter().find(|(s, _)| *s == t.surf).map(|(_, b)| b)?;
    let (dx, dy) = (shape.x - t.shape.x, shape.y - t.shape.y);
    Some(PanelBlocks {
        rects: b.rects.iter().map(|r| [r[0] + dx, r[1] + dy, r[2], r[3]]).collect(),
        clip: [b.clip[0] + dx, b.clip[1] + dy, b.clip[2] + dx, b.clip[3] + dy],
        radius: b.radius,
    })
}

fn is_edge(st: &State, req: &BackdropRequest<'_>) -> bool {
    st.edge.as_ref().and_then(|e| e.canvas_texture()).is_some_and(|t| t == req.marker)
}

fn clip_of(t: &Tile) -> [i32; 4] {
    t.canvas.map(|v| v as i32)
}

/// The renderer's side: called mid-frame for each glass `Image` whose source is the canvas.
struct Hook {
    st: Rc<RefCell<State>>,
}

impl BackdropHook for Hook {
    fn reads(&mut self, req: &BackdropRequest<'_>) -> Option<[f32; 4]> {
        let Ok(mut st) = self.st.try_borrow_mut() else { return None };
        st.pending = None;
        if is_edge(&st, req) {
            st.edge_calls.push(req.source_clip);
            return st.edge.as_mut().and_then(|e| e.reads(req));
        }
        let i = st.tiles.iter().position(|t| clip_of(t) == req.source_clip)?;
        let surf = st.tiles[i].surf;
        if req.in_layer {
            st.failed_now.push((surf, "its glass lies inside a Slint layer (it would go stale)".into(), true));
            return None;
        }
        let Some(shape) = shape_in_frame(&st.tiles[i], req.rect) else {
            st.failed_now.push((surf, format!("Slint drew its glass at {:?}, not its tile's size", req.rect), false));
            return None;
        };
        let frame = (req.target.width(), req.target.height());
        // A7 batch 2: a big panel reads what its frost made first reaches (the tile's material's: 12 px; a menu on the
        // menus' frosted glass 5 px), and its blocks' 24 px frost.
        let read = if let Some(frost) = st.tiles[i].material.frost_first() {
            let p = &st.tiles[i].params;
            let blocks = big_blocks(&st, i, &shape);
            match PanelGlass::read_rect(&shape, p.scale, frost, glass::bend_reach(p), blocks.as_ref(), frame) {
                Ok(r) => r.map(|r| glass::BackdropRead { x: r[0], y: r[1], w: r[2], h: r[3] }),
                Err(e) => {
                    st.failed_now.push((surf, format!("its frost: {e:#}"), false));
                    return None;
                }
            }
        } else {
            glass::backdrop_read(&shape, &st.tiles[i].params, frame)
        };
        let Some(read) = read else {
            st.outside.push(surf);
            return None;
        };
        st.pending = Some((i, shape));
        Some([read.x as f32, read.y as f32, read.w as f32, read.h as f32])
    }

    fn encode(&mut self, req: &BackdropRequest<'_>) -> Option<wgpu::CommandBuffer> {
        let Ok(mut st) = self.st.try_borrow_mut() else { return None };
        if is_edge(&st, req) {
            return encode_edge(&mut st, req);
        }
        let (i, shape) = st.pending.take()?;
        let (surf, at, params) = (st.tiles[i].surf, [st.tiles[i].canvas[0], st.tiles[i].canvas[1]], params_in_frame(&st.tiles[i], &shape));
        let hole = hole_in_frame(&st.tiles[i], &shape);
        let stamp = match &st.stamp {
            Some((set, next, cap)) if *next + 2 <= *cap => Some((set.clone(), *next)),
            _ => None,
        };
        let atlas = st.renderer.atlas_size();
        let copy_size = |r: &GlassRenderer| r.backdrop_texture().map(|t| (t.width(), t.height()));
        let copy = copy_size(&st.renderer);
        // The big panels' way (Settings and the big panels; a menu on the big panels' or the menus' frosted glass): the
        // frost made first, at the tile's material's radius.
        let frost_first = st.tiles[i].material.frost_first();
        let big = frost_first.is_some();
        let blocks = if big { big_blocks(&st, i, &shape) } else { None };
        // Job 5: the surface's kept set (made empty the first frame it is drawn), out of the list while it is used.
        let mut kept: Option<PanelKept> = (big && st.keep).then(|| match st.kept.iter().position(|(s, _)| *s == surf) {
            Some(k) => st.kept.swap_remove(k).1,
            None => PanelKept::default(),
        });
        // The glass log (18 November 2026): a big panel's frost, list fade and blocks are timed on their own passes (each
        // pair of the parts' set taken just before its pass and given back at once when the pass did not run), and the
        // UI renderer's flush that goes before this encoder in its submit (when it flushes) is noted.
        let parts_mark = st.parts.as_ref().map(|p| p.1);
        let compare = if big && st.keep { take_parts(&mut st, 2) } else { None };
        let compare_at = compare.as_ref().map(|(_, a)| *a);
        let frost = if big { take_parts(&mut st, 2) } else { None };
        let ordinal = if st.parts.is_some() { crate::glass_trial::ui_flush_ordinal() } else { None };
        let (mut frost_at, mut fade_at, mut blocks_at) = (frost.as_ref().map(|(_, a)| *a), None, None);
        if big {
            st.panel.set_stamps(frost);
            st.panel.set_compare_stamps(compare);
        }
        let log_flag = big && st.keep && st.parts.is_some();
        let mut flag_copied = false;
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let scope = req.device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut enc = falcon_gpu::submits::encoder(req.device, &wgpu::CommandEncoderDescriptor { label: Some("glass-backdrop") });
            let drawn = if big {
                // A7 batch 2 (Q7-G): the panel's frost first (its material's radius), then its glass from it (the glass
                // reads it as its stage), in this same encoder.
                let frame = (req.target.width(), req.target.height());
                let frost = frost_first.unwrap_or(panel_glass::PANEL_FROST);
                let st = &mut *st;
                match PanelGlass::read_rect(&shape, params.scale, frost, glass::bend_reach(&params), blocks.as_ref(), frame) {
                    Ok(Some(read)) => match match kept.as_mut() {
                        Some(k) => st.panel.frost_kept(req.queue, &mut enc, req.target, read, &shape, params.scale, frost, glass::bend_reach(&params), k),
                        None => st.panel.frost(req.queue, &mut enc, req.target, read, &shape, params.scale, frost, glass::bend_reach(&params)),
                    } {
                        Ok(f) => {
                            let (view, texel0, size, valid) = (f.view.clone(), f.texel0, f.size, f.valid);
                            // The glass log: a frost that recorded no pass wrote no timestamp.
                            if let (Some(a), 0) = (frost_at, st.panel.frost_passes) {
                                give_back(st, a);
                                frost_at = None;
                            }
                            let ts = stamp.as_ref().map(|(s, n)| (s, *n));
                            // Job 5: a kept surface's glass passes are gated by the flag its comparison wrote.
                            let gate = kept.as_ref().and(st.panel.gate()).map(|g| g.bind().clone());
                            let g = match &gate {
                                Some(gb) => st.renderer.encode_backdrop_given_gated(req.queue, &mut enc, &view, texel0, size, valid, &shape, at, &params, ts, gb),
                                None => st.renderer.encode_backdrop_given(req.queue, &mut enc, &view, texel0, size, valid, &shape, at, &params, ts),
                            }
                            .map_err(|e| format!("{e:#}"));
                            // Job 5: the key holds what the glass pass drew from, and its tile; the clean tile is saved
                            // (changed) or restored (unchanged) before the fade and the blocks read the tile.
                            match (g, kept.as_mut()) {
                                (Ok(lay), Some(k)) => {
                                    st.panel.key_extend(k, st.renderer.given_uniforms());
                                    let canvas = st.renderer.canvas_texture().clone();
                                    st.panel.keep_tile(req.queue, &mut enc, &canvas, lay.canvas, k).map(|_| lay).map_err(|e| format!("{e:#}"))
                                }
                                (g, _) => g,
                            }
                        }
                        Err(e) => Err(format!("its frost: {e:#}")),
                    },
                    Ok(None) => Err("the panel lies outside the frame".to_string()),
                    Err(e) => Err(format!("its frost: {e:#}")),
                }
            } else if surf == Surface::ShapeRow {
                let tile = &st.tiles[i];
                let (dx, dy) = (shape.x - tile.shape.x, shape.y - tile.shape.y);
                let mut moved = [shape; glass::MAX_SHAPES];
                let pieces = &mut moved[..tile.pieces.len()];
                for (placed, piece) in pieces.iter_mut().zip(&tile.pieces) {
                    *placed = GlassShape { x: piece.x + dx, y: piece.y + dy, ..*piece };
                }
                st.renderer.encode_backdrop_group(req.queue, &mut enc, req.target, pieces, &shape, at, &params, stamp.as_ref().map(|(s, n)| (s, *n)))
                    .map_err(|e| format!("{e:#}"))
            } else {
                st.renderer.encode_backdrop_with_hole(
                    req.queue,
                    &mut enc,
                    req.target,
                    &shape,
                    hole.as_ref(),
                    at,
                    &params,
                    stamp.as_ref().map(|(s, n)| (s, *n)),
                )
                .map_err(|e| format!("{e:#}"))
            };
            // A7 (P2 C): a big panel's list fade, from the glass just drawn, in this same encoder (no flush, no submit
            // of its own). The fade moves with the panel by the whole device pixels Slint moved it. B4 (19 November
            // 2026): its top edge, while it shows, in the same pass (one more copy and one more draw, no pass of its own).
            let strip = |f: Option<[i32; 4]>, band: Option<u32>, top: bool| -> Option<falcon_gpu::list_fade::Strip> {
                let src = fade_src(at, st.tiles[i].canvas, st.tiles[i].org, f?)?;
                Some(falcon_gpu::list_fade::Strip { src, dst: [0, band? * FADE_BAND_H], top })
            };
            let bottom = strip(st.fades.iter().find(|(s, _)| *s == surf).map(|f| f.1), fade_band(surf), false);
            let top = strip(st.top_fades.iter().find(|(s, _)| *s == surf).map(|f| f.1), top_fade_band(surf), true);
            let strips: Vec<falcon_gpu::list_fade::Strip> = bottom.into_iter().chain(top).collect();
            if drawn.is_ok() && !strips.is_empty() {
                {
                    let canvas = st.renderer.canvas_texture().clone();
                    let tex = st.fade_tex.clone();
                    let stamps = take_parts(&mut st, 2);
                    let taken = stamps.as_ref().map(|(_, a)| *a);
                    let (ran, failed) = match (st.fade.as_mut(), tex) {
                        (Some(pass), Some(tex)) => {
                            pass.set_stamps(stamps);
                            let r = pass.encode_strips(req.queue, &mut enc, &canvas, &tex, &strips).err();
                            pass.set_stamps(None);
                            (r.is_none(), r)
                        }
                        _ => (false, None),
                    };
                    match (ran, taken) {
                        (true, a) => fade_at = a,
                        (false, Some(a)) => give_back(&mut st, a),
                        (false, None) => {}
                    }
                    if let Some(e) = failed {
                        st.failed_now.push((surf, format!("its list fade: {e:#}"), false));
                    }
                }
            }
            // A7 batch 2 (K2b): the blocks, over the panel's glass and after its list fade copied the glass (the list
            // and its blocks fade into the panel's own glass), in this same encoder: one instanced draw.
            if let (Ok(lay), Some(b)) = (&drawn, blocks.as_ref()) {
                let st = &mut *st;
                let canvas = st.renderer.canvas_texture().clone();
                // The glass log: the blocks write at the panel's stamps' base + 2 (0 and 1 are never handed out).
                let stamps = take_parts(st, 2);
                let taken = stamps.as_ref().map(|(_, a)| *a);
                st.panel.set_stamps(stamps.map(|(s, a)| (s, a - 2)));
                let r = match kept.as_mut() {
                    Some(k) => st.panel.blocks_kept(req.queue, &mut enc, &canvas, lay.canvas, lay.canvas_org, &shape, b, params.scale, k),
                    None => st.panel.blocks(req.queue, &mut enc, &canvas, lay.canvas, lay.canvas_org, &shape, b, params.scale),
                };
                let ran = match r {
                    // Its passes ran only when a block showed.
                    Ok(()) => !st.panel.drawn.rects.is_empty(),
                    Err(e) => {
                        st.failed_now.push((surf, format!("its blocks: {e:#}"), false));
                        false
                    }
                };
                match (ran, taken) {
                    (true, a) => blocks_at = a,
                    (false, Some(a)) => give_back(st, a),
                    (false, None) => {}
                }
            }
            // LGLASS: an eased surface drawn: its slot's frame, instant and scale, and the engine's residual row read back
            // after it, in this same encoder (`ease::Ease::read_after`).
            if let (Ok(_), Some(e)) = (&drawn, params.ease[0]) {
                let st = &mut *st;
                st.ease.drawn(e.slot, Instant::now(), params.scale);
                st.ease.read_after(req.device, &mut enc, st.renderer.ease_resid_texture());
            }
            // Job 5: every pass recorded: the CPU key decides whether the full path is forced (before the submit).
            if let (Ok(_), Some(k)) = (&drawn, kept.as_mut()) {
                st.panel.finish(req.queue, k);
                // The glass log's detail: the flag, for `d_panel_kept` (read back a frame or more later).
                if log_flag {
                    if let Some(f) = st.panel.gate().map(|g| g.flag().clone()) {
                        flag_copied = st.flag_log.copy(req.device, &mut enc, &f);
                    }
                }
            }
            let cb = enc.finish();
            let err = poll_ready(scope.pop()).flatten();
            match (drawn, err) {
                (Ok(_), None) => Ok(cb),
                (Err(e), _) => Err(e),
                (_, Some(e)) => Err(format!("a GPU error: {e}")),
            }
        }));
        if big {
            st.panel.set_stamps(None);
            st.panel.set_compare_stamps(None);
        }
        // Job 5: the kept set back in its place. Drawn: this frame's copy is the next frame's to compare with. Not drawn
        // (an error): it is put back but left out of `kept_drawn`, so `end_frame` gives it back at this frame's end and
        // the surface's next frame is forced (nothing kept to compare with); what this frame already wrote to the queue
        // before the failure (its draws' and the comparison's uniforms) still lands at the next submit. After a panic
        // it is given back at once.
        if let Some(mut k) = kept {
            match &r {
                Ok(Ok(_)) => {
                    st.panel.kept_drawn(&mut k);
                    st.kept_drawn.push(surf);
                    st.kept.push((surf, k));
                }
                Ok(Err(_)) => st.kept.push((surf, k)),
                Err(_) => st.panel.forget(&k),
            }
        }
        if st.renderer.atlas_size() != atlas {
            st.atlas_grew = Some(st.renderer.atlas_size());
        }
        // Lane H, H5: a copy made bigger in this frame (none made yet = the frame's format was not known at
        // turn-on; that first one is not a growth).
        if let (Some(before), Some(now)) = (copy, copy_size(&st.renderer)) {
            if now != before {
                st.copy_grew = Some(now);
            }
        }
        // The glass log: a marker whose commands are not submitted writes none of the parts it took.
        if !matches!(r, Ok(Ok(_))) {
            if let Some(m) = parts_mark {
                give_back(&mut st, m);
            }
        }
        match r {
            Ok(Ok(cb)) => {
                if let Some((_, n)) = stamp {
                    st.stamped.push((surf, n));
                    if let Some((_, next, _)) = st.stamp.as_mut() {
                        *next += 2;
                    }
                }
                // The glass log: the big panel's parts (`Part`'s words say what each bounds).
                if flag_copied {
                    st.flag_log.copied();
                }
                if let Some(at) = frost_at {
                    let glass_end = stamp.as_ref().map(|(_, n)| QRef::D(n + 1));
                    // The encoder's first pass: the comparison when the panel is kept, else the frost.
                    let first = QRef::P(compare_at.unwrap_or(at));
                    let mut push = |part: Part, begin: QRef, end: QRef| st.spans.push(Span { part, begin, end });
                    if let Some(c) = compare_at {
                        push(Part::PanelCompare, QRef::P(c), QRef::P(c + 1));
                    }
                    push(Part::PanelFrost, QRef::P(at), QRef::P(at + 1));
                    if let Some(f) = fade_at {
                        push(Part::PanelFade, glass_end.unwrap_or(QRef::P(f)), QRef::P(f + 1));
                    }
                    if let Some(b) = blocks_at {
                        push(Part::PanelBlocks, QRef::P(b), QRef::P(b + 1));
                    }
                    let last = blocks_at.or(fade_at).map(|a| QRef::P(a + 1)).or(glass_end);
                    if let Some(last) = last {
                        push(Part::PanelEncoder, first, last);
                    }
                    if let Some(k) = ordinal {
                        st.copies.push((req.source_clip, Part::PanelCopy, k, first));
                    }
                }
                Some(cb)
            }
            Ok(Err(why)) => {
                st.failed_now.push((surf, why, false));
                None
            }
            Err(_) => {
                st.failed_now.push((surf, "a panic inside the backdrop glass".into(), false));
                None
            }
        }
    }
}

/// A3c: one of the soft edge's bands, recorded inside the same error scope and panic guard as a glass surface.
fn encode_edge(st: &mut State, req: &BackdropRequest<'_>) -> Option<wgpu::CommandBuffer> {
    let stamp = match &st.stamp {
        Some((set, next, cap)) if *next + 2 <= *cap => Some((set.clone(), *next)),
        _ => None,
    };
    let ordinal = if st.parts.is_some() { crate::glass_trial::ui_flush_ordinal() } else { None };
    // The glass log: C2's measure's six passes (the top band runs them), timed at its stamps' base; given back when this
    // band did not run them.
    let c2 = if st.edge.is_some() { take_parts(st, 2) } else { None };
    let c2_at = c2.as_ref().map(|(_, a)| *a);
    let e = st.edge.as_mut()?;
    e.set_c2_stamps(c2);
    let measured_before = e.frame.c2_measured;
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let scope = req.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let cb = e.encode(req, stamp.as_ref().map(|(s, n)| (s, *n)));
        let err = poll_ready(scope.pop()).flatten();
        match (cb, err) {
            (Ok(cb), None) => Ok(cb),
            (Err(e), _) => Err(e),
            (_, Some(e)) => Err(format!("a GPU error: {e}")),
        }
    }));
    encode_edge_done(st, req, r, stamp.map(|(_, n)| n), ordinal, c2_at, measured_before)
}

/// The rest of [`encode_edge`]: the band's record, and the glass log's parts.
fn encode_edge_done(
    st: &mut State,
    req: &BackdropRequest<'_>,
    r: std::thread::Result<Result<wgpu::CommandBuffer, String>>,
    stamp: Option<u32>,
    ordinal: Option<u32>,
    c2_at: Option<u32>,
    measured_before: bool,
) -> Option<wgpu::CommandBuffer> {
    if let Some(e) = st.edge.as_mut() {
        e.set_c2_stamps(None);
    }
    let measured = matches!(r, Ok(Ok(_))) && !measured_before && st.edge.as_ref().is_some_and(|e| e.frame.c2_measured);
    match (c2_at, measured) {
        (Some(at), true) => st.spans.push(Span { part: Part::C2Measure, begin: QRef::P(at), end: QRef::P(at + 1) }),
        (Some(at), false) => give_back(st, at),
        (None, _) => {}
    }
    // SOFTEDGE: a marker whose band an earlier marker drew (Efficient) ran no pass, so its timestamps were not written.
    let empty = st.edge.as_ref().is_some_and(|e| e.frame.last_marker_empty);
    match r {
        Ok(Ok(cb)) => {
            if let (Some(n), false) = (stamp, empty) {
                st.edge_stamped.push((req.source_clip, n));
                if let Some((_, next, _)) = st.stamp.as_mut() {
                    *next += 2;
                }
                // The glass log: the band's copy out of the frame, when a flush goes just before it.
                if let (Some(k), true) = (ordinal, st.parts.is_some()) {
                    st.copies.push((req.source_clip, Part::BandCopy, k, QRef::D(n)));
                }
            }
            Some(cb)
        }
        Ok(Err(why)) => {
            st.failed_now.push((Surface::Edge, why, false));
            None
        }
        Err(_) => {
            st.failed_now.push((Surface::Edge, "a panic inside the soft edge".into(), false));
            None
        }
    }
}

fn poll_ready<F: std::future::Future>(fut: F) -> Option<F::Output> {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(fut).poll(&mut cx) {
        std::task::Poll::Ready(v) => Some(v),
        std::task::Poll::Pending => None,
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod kept_tests;
#[cfg(test)]
mod first_use_tests;
#[cfg(test)]
mod shape_rows_tests;
#[cfg(test)]
mod quality_tests;

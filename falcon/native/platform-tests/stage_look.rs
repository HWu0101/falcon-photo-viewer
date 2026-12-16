//! A3b (15 November 2026), the stage drawn under the bars: the REAL main window (`falcon-ui`'s `MainWindow`) drawn
//! OFFSCREEN by Falcon's patched FemtoVG renderer on a real GPU, headless, in the states the stage's change touches
//! (Fit, zoomed past every bar with the zoomed region tile, the grid dock open and scrolled, the filmstrip hidden,
//! A/B Compare at Fit and zoomed, fullscreen, the Mac's separate title bar) at 100, 125, 150, 175 and 200 % and at
//! a window size whose logical height is not a whole number. Generated pictures only (no photo of anyone's).
//!
//! What it proves: with `FALCON_LOOK_OUT=<folder>` it writes every frame there (raw RGBA, one file per state, plus
//! `hashes.txt`); with `FALCON_LOOK_REF=<folder>` it compares every frame byte for byte with the frames another
//! build wrote there and fails on any difference, naming the state and the first differing pixels. Run once on the
//! commit before a change that must not change the look and once after, and the window is shown to look the same
//! in every state drawn. Without either variable it draws every state once and checks only that it can (a smoke
//! test that keeps the harness building). A process of its own, because it installs its own Slint platform.
//!
//! A3c (15 November 2026), the soft edge: `FALCON_LOOK_HASHES=<file>` compares every edge-off frame's hash with a list
//! written by another build (the frames themselves need not be kept); `FALCON_LOOK_EDGE=1` draws every state with the
//! edge off and on, by the app's own wiring (`stage_look_edge.rs`), and checks the finish line of
//! `BRIEF-A3c-wiring.md` in memory; `FALCON_LOOK_COST=1` measures the edge at 3840 x 2160, 150 %. Without them, one
//! state is drawn with the edge on as a smoke test of the wiring.
//!
//! A2c (15 November 2026), the title bar's row and the show handles on whole pixels: `FALCON_LOOK_TILES=<file>` writes
//! a hash of every 8 x 8 device-pixel tile of every frame (binary, about 1 % of the frames' size), and
//! `FALCON_LOOK_TILES_REF=<file>` compares with such a file and prints, for every frame that differs, the device
//! rectangle covering the differing tiles and their count (`TILES <key> ...`), so a change can be shown to touch only
//! the part of the window it is meant to, without keeping frames.
//!
//! A4 (16 November 2026), the small badges on a picture and the tooltip in glass: `FALCON_LOOK_A4=1` measures the badges
//! over white, black and mid thumbnails and the tooltip's glass (`stage_look_a4.rs`); `FALCON_LOOK_OLD_BADGE=1` draws
//! the badges with their old fill, so the frames can be compared with a build from before the step.
//!
//! A10 (16 November 2026, the rendering round, `PLAN-A10-render-quality.md`): `FALCON_LOOK_SHAPES=<folder>` draws the
//! shapes' evidence set beside its exact reference (`stage_look_shapes.rs`) and nothing else. Every shape's pixels
//! change in that round, so its frames are re-pinned by THE EDGE RULE: `FALCON_LOOK_FLAT=1` draws the generated pictures
//! flat (one colour each, so a picture's own noise is no edge), and `FALCON_LOOK_EDGE_REF=<folder>` compares every frame
//! with the frame another build wrote there (`FALCON_LOOK_OUT`) and fails on a pixel that differs further than 2 real
//! pixels from an edge of the old frame (a pixel whose colour differs at all from a neighbour's, or on the frame's
//! border, the window's own outline: so a change never reaches a flat area); with
//! `FALCON_LOOK_EDGE_REF_EXACT=<scales>` (e.g. `1`) the frames at those scales must be byte for byte the same.
//! `FALCON_LOOK_MENUS=<folder>` writes every list-like menu (the photo menu, the Review tile's, Sort, Language, Open),
//! whole, in the menus' glass at 150 %, over the picture `FALCON_LOOK_MENUS_PHOTO` names (a generated one without it):
//! the pictures for a sheet of the menus' row icons (`stage_look_shapes.rs`, `menus`); it checks nothing.
//!
//! The clean-up's step 1.1 (23 November 2026): `FALCON_LOOK_LOOKS=<folder>` writes every menu, every dialog and the three
//! big panels in legacy blur and with the new glass chosen (the states no other lane draws in both looks), and checks
//! that each surface's inks follow its own glass and that a switch of the look arrives whole in one frame
//! (`stage_look_looks.rs`).
//!
//! The clean-up's glass pictures (23 November 2026): `FALCON_LOOK_GLASSPICS=<folder>` writes, in both looks, every state that
//! draws a surface's glass picture or a dark-glass label pill and that no other lane draws (`stage_look_glasspics.rs`):
//! pictures only, compared byte for byte with a set another build wrote.
//!
//! The clean-up's step 1.7, part B (a) (23 November 2026): `FALCON_LOOK_LIBREVIEW=<folder>` writes the Review panel over
//! the Library in both looks at 100 and 150 % (a short list from two folders, a long one at its top, middle and end, a
//! hovered tile, a selected one, the head with its counts, a tile's menu) and checks the tiles built and the scroll
//! (`stage_look_libreview.rs`); `FALCON_LOOK_REVIEW=<folder>` is the photo view's panel to compare it with.
//!
//! The fix round's job 3 (24 November 2026): `FALCON_LOOK_SETMEMORY=<folder>` writes Settings at the top, at a place it
//! was left at, and in the first frame after it is opened again, and checks that this first frame is the frame it was
//! left at and that a new window opens it at the top (`stage_look_setmemory.rs`).
//!
//! LGLASS (25 November 2026): `FALCON_LOOK_LGLASS_COST=1` measures the Library's glass over the moving roll at 1800 x 1200
//! and 150 %: the interface's time and the graphics card's span per frame while the roll moves, with the four floating
//! surfaces solid and no shade below the bar, with the shade only, and with the shade and their glass
//! (`stage_look_lglass.rs`); it checks nothing. `FALCON_LOOK_LGLASS_SHEET=<folder>` writes, at 100 %, the frames the
//! owner's sheet of those surfaces is made from (the backdrop their glass reads, and their contents alone) for the
//! Python real glass to draw the glass under them; it checks nothing. LGLASS2 (26 November 2026):
//! `FALCON_LOOK_LGLASS2_SHEET=<folder>` writes, at 100 %, the photo menu's frames for the owner's sheet of the menus' glass
//! trial (the backdrop its glass reads, and its contents alone, `stage_look_lglass2.rs`); it checks nothing. LGLASS3:
//! `FALCON_LOOK_LGLASS3_LISTS=<folder>` writes the font list and the two jump lists, each open over its panel (the
//! panel's glass the app's own on the real frame), for the Python real glass to draw each list's glass; it checks
//! nothing. The title bar's folder row: `FALCON_LOOK_ROWMENU=<folder>` writes, at 150 %, the row at rest and under
//! the pointer (a folder's name, its "›"), three folders' menus and, at 960 px, the row and the list behind "…"
//! (`stage_look_rowmenu.rs`), for the Python real glass to draw each menu's glass; it checks nothing.
//! `FALCON_LOOK_ROWARROWS=<folder>` writes, at 150 % in a 4K window, the row's arrows in both pill ways (the photo
//! view's row at rest and under the pointer, the Library's row running to a folder below its own) and checks that
//! each "›" is the colour of its name (`stage_look_rowmenu::arrows`, 2 December 2026).
//! The Sort menu's folder overview (30 November 2026): `FALCON_LOOK_OVERVIEW=<folder>` writes, at 150 %, the Sort menu
//! with the overview (three folders, one, 82, Merged; the line at rest, under the pointer, held; the Library's), in
//! the new glass for the Python real glass and in legacy blur (`stage_look_overview.rs`); it checks nothing.
//! The front page of folder cards (29 November 2026): `FALCON_LOOK_FRONTPAGE=<folder>` writes, at 150 %, a year's front
//! page in a 4K window, an event's page with the Back button in each way and look, and the year's page at 1200 and 960 px
//! (`stage_look_frontpage.rs`), from the cards the real wiring made; it checks nothing.
//! The Folders panel (29 November 2026): `FALCON_LOOK_FOLDERS=<folder>` writes, at 150 %, the panel at rest, after one
//! and two presses on its reveal button, under the pointer, with its switch live, in legacy blur and in the smallest
//! window (`stage_look_folders.rs`), from the rows the real panel made, for the Python real glass to draw its glass and
//! its block; it checks nothing.
//! "Go to folder" (30 November 2026): `FALCON_LOOK_GOTO=<folder>` writes, at 150 %, the Folders panel with its search
//! field at rest, typed in and holding text over the tree, the pinned list, the folders found and "No folder named", in
//! both looks, the folder menu with its row "Go to folder…" and the start screen behind the panel
//! (`stage_look_goto.rs`), from the rows the real search made; it checks nothing. `FALCON_LOOK_GOTO_INKS=1` (with the
//! same rows and `FALCON_LOOK_GOTO_PINS`) checks the colour of the panel's icons and of the start screen's "+" in both
//! looks, from their pixels (`stage_look_goto::inks`, 2 December 2026).
//! The pinned folders on the start screen (29 November 2026): `FALCON_LOOK_PINS=<folder>` writes, at 150 %, the start
//! screen with three, nine, one away and no pins, the card under the pointer, the block's cloud and the folder menu's pin
//! row (`stage_look_pins.rs`), from the cards the real start screen state made; it checks nothing.
//! The Library's bottom bar in narrow windows and the roll's soft top edge (30 November 2026): `FALCON_LOOK_BAR=<folder>`
//! writes the Library in Timeline over covers made from the approved test set (`FALCON_LOOK_BAR_COVERS=<folder>`) at the
//! owner's size, the smallest window and half a 1080p screen, in both looks, and the roll's top at rest and scrolled
//! (`stage_look_bar.rs`), for the Python real glass to draw the bars' glass; it checks nothing. With
//! `FALCON_LOOK_BAR_GONE=1` (3 December 2026) it writes the Library on a folder it cannot read instead (the folder with an
//! x and "Couldn't read this folder"), at 100 % and 150 %, in both looks, and reads no covers; beside each, the photo
//! view's own "Couldn't read this folder" with its plain folder and with the folder with an x (6 December 2026).
//! The Library's title bar before any photo was opened, and the floating heading at rest and under the pointer (30
//! November 2026): `FALCON_LOOK_FIX21B=<folder>` writes the Library by folder at 150 % in a 4K window over covers made
//! from the approved test set (`FALCON_LOOK_FIX21B_COVERS=<folder>`), in both looks (`stage_look_fix21b.rs`), for the
//! Python real glass to draw the heading's glass; it checks nothing.
//! The end-of-folder notice and the "Drive disconnected" notification (30 November 2026): `FALCON_LOOK_NOTICES=<folder>`
//! writes, at 150 % in a 4K window over a photo, both cards and the bell's list with the drive's row, in both looks
//! (`stage_look_notices.rs`), for the Python real glass to draw their glass; it checks nothing.
//! The blue glow on new photos and the "Copy path" row (30 November 2026): `FALCON_LOOK_MARKS=<folder>` writes, at 150 %
//! over covers made from the approved test set (`FALCON_LOOK_MARKS_COVERS=<folder>`), the Library's tiles (ordinary,
//! selected, current, NEW at four moments, and one breath) in both looks and the photo menu in legacy blur
//! (`stage_look_marks.rs`); it checks nothing.
//! The lag round's picture counts (1 December 2026): `FALCON_LOOK_PICTURES=1` prints, for five things a person does at
//! 3840 x 2160 and 150 %, the textures made for run-time pictures and those taken from the card, upstream's way and the
//! shared way (`stage_look_pictures.rs`); it checks nothing. `FALCON_LOOK_UPSTREAM_TEXTURES=1` draws any lane as before the
//! shared pictures and the kept shadow masks (a texture for each element's picture, every shadow blurred when made), so a
//! lane's frames can be compared byte for byte, the two ways, from one build.
//! What a surface's first picture makes (1 December 2026): `FALCON_LOOK_FIRSTUSE=legacy` or `=glass` opens every menu,
//! big panel, dialog, hover, the Library and a front page once, at 150 % in a 4K window, on the backend named by
//! `FALCON_LOOK_FIRSTUSE_BACKEND` (`vulkan` or `dx12`), and prints the pipelines the drawing library compiled inside each
//! one's pictures (`stage_look_firstuse.rs`). With `FALCON_LOOK_FIRSTUSE_WARM=1` it is a guard: the app's list of
//! pipelines is prepared first and no surface may compile one; `=late` is the person faster than that preparation.
#![expect(clippy::duplicate_mod, reason = "each picture lane compiles the app's badge page (`roll_badges.rs`) into its own module, as it does the other app files it draws")]

mod stage_look_edge;
use stage_look_edge::EdgeRun;
// The clean-up's step 1.4 (e) (23 November 2026): the dialog stack (`../src/dialog_stack.rs`, compiled in here), wired in
// `rig` as the app wires it: without it no dialog would dim the title bar, block a toast or answer Escape.
#[path = "../src/dialog_stack.rs"]
mod dialog_stack;
// The clean-up's step 1.2 (23 November 2026): the glass registry (`../src/glass_registry.rs`, compiled in here): its lists
// made in `rig` as the app makes them, and its ids, reports and slots for the lanes that stand in for `BeforeRendering`
// (`stage_look_a4`, `stage_look_shapes`, `stage_look_libreview`). A lane uses a part of it, so the rest is allowed unused.
#[path = "../src/glass_registry.rs"]
#[expect(dead_code, reason = "the picture lane reads only the registry's table and frame half of this app file")]
mod glass_registry;

/// A photo-fed panel's rectangle in the stage (stage logical px, the space its old root rectangle had): its host's report
/// to the glass registry (`row`: a `GlassId` or `SceneHost` index; window px) less the stage's place.
pub(crate) fn stage_rect(ui: &MainWindow, row: usize) -> falcon_ui::GlassRect {
    let g = glass_registry::reports(ui, [row])[0].rect.clone();
    falcon_ui::GlassRect { x: g.x - ui.get_stage_x(), y: g.y - ui.get_content_top(), w: g.w, h: g.h }
}
// The clean-up's step 1.5 (b) (23 November 2026): the confirm dialog's spec, publisher, door and answers
// (`../src/confirm_dialog_core.rs`, compiled in here; its header says why that file is the cut), wired in `rig` as the app
// wires it, so a lane tells it its facts through the app's own commands ([`confirm_state`]), opens a kind through the
// same door and spec as the app ([`ask_confirm`]) and draws what the app draws. A lane uses a part of it, so the rest is
// allowed unused.
#[path = "../src/confirm_dialog_core.rs"]
#[expect(dead_code, reason = "the picture lane drives only the confirm dialog's drawing half of this app file")]
mod confirm_dialog;
// The clean-up's step 1.6 (c) (23 November 2026): the photo menu's rows, facts and door (`../src/photo_menu_core.rs`,
// compiled in here; its header says why that file is the cut), wired in `rig` as the app wires it ([`photo_menu::wire_view`]),
// so a lane opens both menus through the same door as the app and draws the rows the app draws. A lane uses a part of
// it, so the rest is allowed unused.
#[path = "../src/photo_menu_core.rs"]
#[expect(dead_code, reason = "the picture lane drives only the photo menu's drawing half of this app file")]
mod photo_menu;
/// The two word lookups the confirm dialog's spec reads (`falcon-native`'s `i18n`), as they answer while Falcon speaks
/// English, the source language: the lanes draw in English, and the app's lookup needs the language packs its build
/// embeds.
mod i18n {
    pub(crate) fn tr(english: &'static str) -> &'static str {
        english
    }
    pub(crate) fn tr_counted(one: &'static str, other: &'static str, n: u64) -> &'static str {
        if n == 1 { one } else { other }
    }
}
// A4 (16 November 2026): the small badges on a picture and the tooltip in glass (`FALCON_LOOK_A4=1`).
mod stage_look_a4;
// A7 batch 2 (16 November 2026): C2, the title bar's soft edge over bright pictures (`FALCON_LOOK_EDGE=1`, "c2").
mod stage_look_c2;
// A7 batch 2: the big panels' blocks move with their words in the same frame (`FALCON_LOOK_EDGE=1`, "blocks").
mod stage_look_panel;
// A8 (16 November 2026): the dim behind a dialog, soft at the top and over the title bar (`FALCON_LOOK_EDGE=1`, "dialogs").
mod stage_look_dialogs;
// A9 (16 November 2026): the thumbnails' edge on the soft edge (`FALCON_LOOK_EDGE=1`, "tiles").
mod stage_look_tiles;
mod stage_look_roll;
// A10 (16 November 2026): the shapes' evidence set beside its exact reference (`FALCON_LOOK_SHAPES=<folder>`).
mod stage_look_shapes;
// B3 (17 November 2026): the Library alone, nothing of the photo view drawn under or over it (`FALCON_LOOK_ALONE=1`).
mod stage_look_alone;
// The fewer-passes job (18 November 2026): the render passes of the real window's states, pinned (`FALCON_LOOK_PASSES=1`
// alone, and in the default run).
mod stage_look_passes;
// B3 (18 November 2026): the filmstrip's folder divider, pictures only (`FALCON_LOOK_DIVIDER=<folder>`).
mod stage_look_divider;
// B3 (18 November 2026): the Library's hovered tile, pictures, and the lift at its rounded corner in the new glass,
// checked (`FALCON_LOOK_HOVER=<folder>`).
mod stage_look_hover;
// B5 (22 November 2026): marking in the Library, the roll tile's badges beside the grid tile's, pictures and
// measurements (`FALCON_LOOK_B5MARKS=<folder>`).
mod stage_look_b5marks;
// B5, the second job: choosing tiles and the rejected frame, the roll's tile beside the grid's (`FALCON_LOOK_B5PICK=<folder>`).
mod stage_look_b5pick;
// B5 part 1c: the photo menu on a roll tile beside the grid tile's (`FALCON_LOOK_B5MENU=<folder>`).
mod stage_look_b5menu;
// The clean-up's step 1.1 (23 November 2026): the menus, the dialogs and the big panels in both looks, each surface's
// inks on its own glass only, and the look arriving whole in one frame (`FALCON_LOOK_LOOKS=<folder>`).
mod stage_look_looks;
// The clean-up's glass pictures (23 November 2026): every state that draws a surface's glass picture or a dark-glass
// label pill and that no other lane draws, in both looks, pictures only (`FALCON_LOOK_GLASSPICS=<folder>`).
mod stage_look_glasspics;

// The glass of the title bar's small pieces in "Glass pills" (`../src/glass_backdrop/bar_glass.rs`, compiled in here), so the
// title bar's lanes draw the app's numbers.
#[path = "../src/glass_backdrop/bar_glass.rs"]
mod bar_glass;
// GLASSEFF (5 December 2026): the glass quality's steps (`../src/glass_step.rs`, compiled in here), so the lanes draw a
// step with the app's own change to the glass's parameters; and the owner's sheet of the Look card and of Full beside
// Efficient for each kind of glass that changes (`FALCON_LOOK_GLASSEFF=<folder>`); GLASSSWITCH (6 December 2026): the Look
// card alone on each cell of the switch of two and in legacy blur (`FALCON_LOOK_GLASSSWITCH=<folder>`).
#[path = "../src/glass_step.rs"]
#[allow(dead_code, reason = "the lanes use the steps, not the switch's levels")]
mod glass_step;
mod stage_look_glasseff;
// SOFTEDGE (5 December 2026): the owner's sheet of the soft edge at the glass quality's Full beside its Efficient
// (`FALCON_LOOK_SOFTEDGE=<folder>`).
mod stage_look_softedge;
// The title bar's right part two ways, the row of folders and the M3 view icons (`FALCON_LOOK_TBWAYS=<folder>`).
mod stage_look_tbways;
// 24 November 2026: the title bar's row of folders (`../src/title_row.rs`, compiled in here; `crate::ui` is the interface
// crate), so the lane that draws photo steps (`stage_look_tbways::hidden`) publishes the names and decides the row with
// the app's own code, in the app's order.
#[path = "../src/title_row.rs"]
#[expect(dead_code, reason = "the app file's rows (`title_row_tests.rs`) are compiled in with it but not run: a lane has no test harness, so their shared constant is not read")]
mod title_row;
// `title_row.rs` times its folder menu's fill with the app's `late_frames::callback`; a lane has no recorder, so here
// the name is a value that does nothing.
mod late_frames {
    pub(crate) struct Callback;
    pub(crate) fn callback(_name: &'static str) -> Callback {
        Callback
    }
}
use falcon_ui as ui;
// An empty folder draws nothing of the earlier photo, in pictures and checked (`FALCON_LOOK_STRIP=<folder>`).
mod stage_look_strip;
// B3 (18 November 2026): the photo counter's order icon and the Sort menu's order rows, pictures only
// (`FALCON_LOOK_ORDER=<folder>`).
mod stage_look_order;
// B3 (19 November 2026): the Library in the full view, the bottom bar hidden and shown, pictures only
// (`FALCON_LOOK_FULLBAR=<folder>`).
mod stage_look_fullbar;
// B3 (19 November 2026): the bottom bar alone with its Folder | Timeline switch at rest and with the pointer on Timeline,
// pictures only (`FALCON_LOOK_FTGAP=<folder>`).
mod stage_look_ftgap;
// B4 (19 November 2026): the Library's bottom bar in Timeline, with the note, the reading line and a Days roll, pictures
// only (`FALCON_LOOK_TIMELINE=<folder>`).
mod stage_look_timeline;
// GROUPS (27 November 2026): the Library's Folder groups as categories, their folder hint and their expansion, pictures
// only (`FALCON_LOOK_GROUPS=<folder>`).
mod stage_look_groups;
// HEADSPACE (28 November 2026): the spacing of the Library's headings at 3840 x 2160, 150 %, pictures only
// (`FALCON_LOOK_HEADSPACE=<folder>`).
mod stage_look_headspace;
// B4 step 7b (19 November 2026): the timeline's cards with their label rows and the pointer on a card, pictures only
// (`FALCON_LOOK_CARDS=<folder>`).
mod stage_look_cards;
mod stage_look_badges;
#[cfg(windows)]
mod stage_look_shaders;
// B3 (18 November 2026): the Photo | Library switch's icons exactly centred, measured (`FALCON_LOOK_SWITCH=<folder>`).
mod stage_look_switch;
// B3 (19 November 2026): the switch as a two-cell seg slider, the Library button, and the Library's scroll bar beside
// the window's edge, pictures only (`FALCON_LOOK_SEG=<folder>`).
mod stage_look_seg;
// LIBFIX (5 December 2026): the Eco leaf beside the cache bar and alone when the bar hides, pictures only
// (`FALCON_LOOK_LEAF=<folder>`).
mod stage_look_leaf;
// EDGES (27 November 2026): the Library's two side edges at 3840 x 2160, 150 %, pictures only (`FALCON_LOOK_EDGES=<folder>`).
mod stage_look_edges;
// B4 (19 November 2026): the Library's four seg sliders have no line on their tracks, by run length
// (`FALCON_LOOK_RIM=<folder>`).
mod stage_look_rim;
// B4 (19 November 2026): the small two-sided switch's equal distances and no line, measured in the real window, with what
// later parts of the round add to it (`FALCON_LOOK_PILL=<folder>`).
mod stage_look_pill;
// B4 seam (19 November 2026): no ground between a tile's frame and its picture at the corners (`FALCON_LOOK_SEAM=<folder>`).
mod stage_look_seam;
// Codex review 61, B1 and B2 (22 November 2026): in legacy blur the Review tile's caption over its picture box's shadow,
// and the filmstrip's folder divider at its design top (`FALCON_LOOK_FIX61=<folder>`).
mod stage_look_fix61;
// B4 (19 November 2026): the soft top edge of the big panels' lists, in pictures and measured
// (`FALCON_LOOK_TOP_FADE=<folder>`); its two calls that read the top edge live in their own file.
mod stage_look_topfade;
mod stage_look_topfade_api;
// B4 (19 November 2026): the corner surfaces as far above the filmstrip's thumbnails as from the side, and the bars'
// soft falloff with no photo under them, in pictures and measured (`FALCON_LOOK_B4EDGE=<folder>`); the calls that differ
// from the commit before it live in their own file.
mod stage_look_b4edge;
mod stage_look_b4edge_api;
// The clean-up's step 1.7, part A (23 November 2026): the photo view's Review panel over a long list, in pictures
// (`FALCON_LOOK_REVIEW=<folder>`) and timed (`FALCON_LOOK_REVIEW_COST=1`).
mod stage_look_review;
// The clean-up's step 1.7, part B (a) (23 November 2026): the Review panel over the Library, in pictures
// (`FALCON_LOOK_LIBREVIEW=<folder>`).
mod stage_look_libreview;
// The fix round's job 3 (24 November 2026): Settings reopens where it was left, in its first drawn frame
// (`FALCON_LOOK_SETMEMORY=<folder>`).
mod stage_look_setmemory;
// LGLASS (25 November 2026): the Library's glass over the moving roll, its cost (`FALCON_LOOK_LGLASS_COST=1`).
mod stage_look_lglass;
// LGLASS2 (26 November 2026): the photo menu's frames for the owner's sheet of the menus' glass trial
// (`FALCON_LOOK_LGLASS2_SHEET=<folder>`).
mod stage_look_lglass2;
// The title bar's folder row: its arrows, their menus and the list behind "…", the frames of the owner's sheet
// (`FALCON_LOOK_ROWMENU=<folder>`).
mod stage_look_rowmenu;
// The title bar's folder menu: what its opening costs a frame (`FALCON_LOOK_LAG12_COST=<folder>`).
mod stage_look_lag12;
// The Sort menu's folder overview: the frames of the owner's sheet (`FALCON_LOOK_OVERVIEW=<folder>`). The bars' row is
// the app's own code (`../src/sort_overview/row.rs`), and the legacy frost is made with the app's own blur
// (`../src/glass_blur.rs`), both compiled in here.
#[path = "../src/sort_overview/row.rs"]
#[allow(dead_code)]
mod overview_row;
#[path = "../src/glass_blur.rs"]
#[allow(dead_code, unused_imports)]
mod glass_blur;
mod stage_look_overview;
// The front page of folder cards: the frames of the owner's sheet (`FALCON_LOOK_FRONTPAGE=<folder>`).
mod stage_look_frontpage;
// The Folders panel: the frames of the owner's sheet (`FALCON_LOOK_FOLDERS=<folder>`).
mod stage_look_folders;
// ULTRAUI (7 December 2026): the Ultrafast switch on the browse-speed panel and its Detail cell in Settings, the frames
// of the owner's sheet in both looks (`FALCON_LOOK_ULTRAUI=<folder>`, `FALCON_LOOK_ULTRAUI_PHOTO=<folder>`: a decoded test photo).
mod stage_look_ultraui;
// The Folders panel: what a fold costs a frame (`FALCON_LOOK_PANEL24_COST=<folder>`), and the frames of the owner's
// sheet for the arrows, the view buttons and the pinned list (`FALCON_LOOK_PANEL24_SHEET=<folder>`).
mod stage_look_panel24;
// The lag round: what an open of Settings and of the events centre, and a settle of the info panel, cost a picture
// (`FALCON_LOOK_LAG10_COST=1`).
mod stage_look_lag10;
// The Folders panel: what its entering slide costs a frame (`FALCON_LOOK_LAG11_SLIDE=<folder>`; it checks nothing).
mod stage_look_lag11;
// The Review panel, the toast and the export sheet: what their entering slide costs (`FALCON_LOOK_LAG13_SLIDE=1`;
// it checks nothing).
mod stage_look_lag13;
// "Go to folder", the Folders panel's search field and its list: the frames of the owner's sheet
// (`FALCON_LOOK_GOTO=<folder>`).
mod stage_look_goto;
// The pinned folders on the start screen: the frames of the owner's sheet (`FALCON_LOOK_PINS=<folder>`).
mod stage_look_pins;
// LAG4 (1 December 2026): what the drawing library makes in each surface's first picture, and the row that after the
// app's warm-up it makes nothing (`FALCON_LOOK_FIRSTUSE=legacy` or `=glass`).
mod stage_look_firstuse;
// The Library's bottom bar in narrow windows and the roll's soft top edge: the frames of the owner's sheet
// (`FALCON_LOOK_BAR=<folder>`).
mod stage_look_bar;
// The Library's title bar before any photo was opened and the floating heading under the pointer: the frames of the
// owner's FIX21B sheet (`FALCON_LOOK_FIX21B=<folder>`).
mod stage_look_fix21b;
// The end-of-folder notice and the "Drive disconnected" notification: the frames of the owner's sheet
// (`FALCON_LOOK_NOTICES=<folder>`).
mod stage_look_notices;
// The blue glow on new photos and the "Copy path" row: the frames of the owner's sheet (`FALCON_LOOK_MARKS=<folder>`).
mod stage_look_marks;
// The lag round's picture counts: textures made and taken from the card for five things a person does
// (`FALCON_LOOK_PICTURES=1`).
mod stage_look_pictures;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use falcon_ui::{FilmItem, MainWindow, Theme};
use slint::platform::femtovg_renderer::FemtoVGWGPURenderer;
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::wgpu_29::wgpu;
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

struct Gpu {
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn gpu() -> Option<Gpu> {
    let desc = wgpu::InstanceDescriptor::new_without_display_handle();
    gpu_on(desc)
}

fn gpu_on(desc: wgpu::InstanceDescriptor) -> Option<Gpu> {
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: falcon_gpu::app_device_limits(&adapter.limits()), // the app's own device limits (the review's fix 0)
        // A3c: GPU timestamps for the cost run, where the adapter has them (nothing drawn depends on it).
        required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
        ..Default::default()
    }))
    .ok()?;
    Some(Gpu { instance, device, queue })
}

fn read_rgba(gpu: &Gpu, tex: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (tex.width(), tex.height());
    let row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (row * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    gpu.queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let mapped = buf.slice(..).get_mapped_range();
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for r in 0..h as usize {
        let at = r * row as usize;
        out.extend_from_slice(&mapped[at..at + (w * 4) as usize]);
    }
    out
}

struct Headless {
    window: slint::Window,
    renderer: FemtoVGWGPURenderer,
    size: Cell<slint::PhysicalSize>,
}

impl WindowAdapter for Headless {
    fn window(&self) -> &slint::Window {
        &self.window
    }
    fn size(&self) -> slint::PhysicalSize {
        self.size.get()
    }
    fn renderer(&self) -> &dyn slint::platform::Renderer {
        &self.renderer
    }
    // A10 (the rest frame): counted, so a row can draw a frame only when one is asked for, as the app's event loop does.
    fn request_redraw(&self) {
        REDRAWS.with(|r| r.set(r.get() + 1));
    }
}

thread_local! {
    /// The frames asked for (`Headless::request_redraw`: by a property change the window shows, or by the renderer).
    static REDRAWS: Cell<u32> = const { Cell::new(0) };
    static NEXT: RefCell<Option<Rc<Headless>>> = const { RefCell::new(None) };
    /// The animation clock: the frames are drawn after every animation has ended, whatever the machine's speed.
    static CLOCK: Cell<Duration> = const { Cell::new(Duration::ZERO) };
    /// A7 batch 2: the generated pictures' brightness (C2's row over pictures darker than its threshold draws them at
    /// half). 1 everywhere else: the pictures exactly as before.
    static DIM: Cell<f32> = const { Cell::new(1.0) };
    /// The confirm dialog's state of the window `rig` made last ([`confirm_state`]).
    static CONFIRM: RefCell<Option<Rc<confirm_dialog::State>>> = const { RefCell::new(None) };
}

struct HeadlessPlatform;
impl Platform for HeadlessPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(NEXT.with(|n| n.borrow_mut().take()).expect("a prepared window adapter"))
    }
    fn duration_since_start(&self) -> Duration {
        CLOCK.with(Cell::get)
    }
}

fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| (h ^ u64::from(x)).wrapping_mul(0x0100_0000_01b3))
}

/// A generated picture with detail at every pixel (a shift of a fraction of a pixel changes its drawing).
/// A10: the edge rule. `None` when every pixel that differs lies within 2 real pixels (Chebyshev) of an edge of the old
/// frame, and, with `exact`, when nothing differs at all. An edge pixel is one whose colour differs from a 4-neighbour's in
/// any channel by any amount, or one on the frame's border (the window's own rounded outline ends there): with the
/// generated pictures flat, only drawn things have edges, and some shapes differ from their ground by a few levels only
/// (a segmented control's track), while a blurred shadow, drawn from a rounded shape, changes across its whole blur when
/// that shape's rim does. Prints the count of differing pixels and the largest difference either way.
fn edge_rule(key: &str, old: &[u8], new: &[u8], phys: (u32, u32), exact: bool) -> Option<String> {
    let (w, h) = (phys.0 as i64, phys.1 as i64);
    let px = |x: i64, y: i64| -> &[u8] {
        let i = ((y * w + x) * 4) as usize;
        &old[i..i + 3]
    };
    let edge = |x: i64, y: i64| -> bool {
        if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
            return true;
        }
        let c = px(x, y);
        [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
            .iter()
            .filter(|&&(u, v)| u >= 0 && v >= 0 && u < w && v < h)
            .any(|&(u, v)| px(u, v) != c)
    };
    let (mut n, mut far, mut worst, mut first) = (0usize, 0usize, 0i32, None);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            if old[i..i + 4] == new[i..i + 4] {
                continue;
            }
            n += 1;
            worst = worst.max((0..4).map(|c| (i32::from(old[i + c]) - i32::from(new[i + c])).abs()).max().unwrap_or(0));
            let near = (-2..=2).any(|dy| (-2..=2).any(|dx| {
                let (u, v) = (x + dx, y + dy);
                u >= 0 && v >= 0 && u < w && v < h && edge(u, v)
            }));
            if !near {
                far += 1;
                first.get_or_insert((x, y));
            }
        }
    }
    println!("EDGE-RULE {key}: {n} pixels differ (largest {worst} of 255), {far} further than 2 px from an edge");
    if far > 0 {
        return Some(format!("{key}: {far} pixels differ further than 2 px from an edge, first at {first:?}"));
    }
    if exact && n > 0 {
        return Some(format!("{key}: {n} pixels differ where the frame must be byte for byte the same"));
    }
    None
}

fn picture(w: u32, h: u32, seed: u32) -> Image {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    // A10: `FALCON_LOOK_FLAT=1`: one colour per picture (the edge rule needs a picture with no edges of its own).
    if std::env::var("FALCON_LOOK_FLAT").as_deref() == Ok("1") {
        let c = Rgba8Pixel { r: (40 + seed * 53 % 180) as u8, g: (40 + seed * 97 % 180) as u8, b: (40 + seed * 31 % 180) as u8, a: 255 };
        buf.make_mut_slice().fill(c);
        return Image::from_rgba8(buf);
    }
    for (i, p) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let n = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663) ^ seed.wrapping_mul(83_492_791)) >> 7;
        *p = Rgba8Pixel {
            r: ((x * 255 / w.max(1)) as u8).wrapping_add((n & 31) as u8),
            g: ((y * 255 / h.max(1)) as u8).wrapping_add(((n >> 5) & 31) as u8),
            b: (((x + y + seed * 40) & 255) as u8) ^ ((n >> 10) & 63) as u8,
            a: 255,
        };
    }
    let dim = DIM.with(Cell::get);
    if dim != 1.0 {
        for p in buf.make_mut_slice() {
            for c in [&mut p.r, &mut p.g, &mut p.b] {
                *c = (f32::from(*c) * dim).round() as u8;
            }
        }
    }
    Image::from_rgba8(buf)
}

fn tiles(count: usize, first_idx: usize, cur: usize) -> slint::ModelRc<FilmItem> {
    let v: Vec<FilmItem> = (0..count)
        .map(|i| {
            let idx = first_idx + i;
            FilmItem {
                thumb: picture(120, 80, 100 + idx as u32),
                number: (idx + 1).to_string().into(),
                badge: "JPG".into(),
                current: idx == cur,
                valid: true,
                idx: idx as i32,
                rating: (idx % 6) as i32,
                flag: idx % 7 == 3,
                ..Default::default()
            }
        })
        .collect();
    slint::ModelRc::new(slint::VecModel::from(v))
}

/// The window's whole state for one picture. Every field is written for every state, so a state never inherits
/// anything from the one drawn before it.
#[derive(Clone, Copy)]
struct State {
    name: &'static str,
    zoom: f32,
    pan: (f32, f32),
    region: bool,
    grid: bool,
    grid_scroll: f32,
    film: bool,
    compare: bool,
    cmp_pan: (f32, f32),
    immersive: bool,
    mac_host: bool,
    aspect: f32,
}

const BASE: State = State {
    name: "",
    zoom: 1.0,
    pan: (0.0, 0.0),
    region: false,
    grid: false,
    grid_scroll: 0.0,
    film: true,
    compare: false,
    cmp_pan: (0.0, 0.0),
    immersive: false,
    mac_host: false,
    aspect: 1.5,
};

fn states() -> Vec<State> {
    vec![
        State { name: "fit", ..BASE },
        State { name: "fit-portrait", aspect: 0.66, ..BASE },
        State { name: "fit-grid", grid: true, ..BASE },
        State { name: "fit-grid-portrait", grid: true, aspect: 0.66, ..BASE },
        // Zoomed so the photo passes the title bar, the filmstrip's band and the grid dock; then panned to the
        // limits the other way. The region tile lies over the middle of the photo, across a bar.
        State { name: "zoom", zoom: 3.3, pan: (37.25, -21.5), region: true, ..BASE },
        State { name: "zoom-grid", zoom: 3.3, pan: (-55.5, 63.75), region: true, grid: true, ..BASE },
        State { name: "zoom-grid-scrolled", zoom: 2.2, pan: (12.0, 7.5), region: true, grid: true, grid_scroll: 131.5, ..BASE },
        State { name: "zoom-grid-nofilm", zoom: 2.7, pan: (-3.5, 41.0), region: true, grid: true, grid_scroll: 47.0, film: false, ..BASE },
        State { name: "grid-scrolled-fit", grid: true, grid_scroll: 300.25, ..BASE },
        State { name: "compare-fit", compare: true, ..BASE },
        State { name: "compare-fit-grid", compare: true, grid: true, ..BASE },
        State { name: "compare-zoom-grid", compare: true, grid: true, zoom: 2.6, cmp_pan: (0.4, -0.7), region: true, ..BASE },
        State { name: "compare-zoom-nofilm", compare: true, zoom: 3.1, cmp_pan: (-0.9, 0.55), region: true, film: false, ..BASE },
        State { name: "fullscreen-zoom", immersive: true, zoom: 2.4, pan: (20.0, -30.0), region: true, ..BASE },
        State { name: "mac-host-zoom", mac_host: true, zoom: 2.9, pan: (-10.0, 25.0), region: true, grid: true, grid_scroll: 60.0, ..BASE },
    ]
}

struct Rig {
    adapter: Rc<Headless>,
    ui: MainWindow,
    target: wgpu::Texture,
}

fn rig(gpu: &Gpu, scale: f32, phys: (u32, u32)) -> Rig {
    let renderer = FemtoVGWGPURenderer::new(gpu.instance.clone(), gpu.device.clone(), gpu.queue.clone()).expect("renderer");
    let adapter = Rc::new_cyclic(|weak: &Weak<Headless>| {
        let weak: Weak<dyn WindowAdapter> = weak.clone();
        Headless { window: slint::Window::new(weak), renderer, size: Cell::new(slint::PhysicalSize::new(phys.0, phys.1)) }
    });
    NEXT.with(|n| *n.borrow_mut() = Some(adapter.clone()));
    let ui = MainWindow::new().expect("the main window");
    dialog_stack::wire(&ui);
    photo_menu::wire_view(&ui);
    let confirm = confirm_dialog::State::new();
    confirm_dialog::wire_markup(&ui, confirm.clone());
    CONFIRM.with(|c| *c.borrow_mut() = Some(confirm));
    glass_registry::init(&ui);
    let _ = slint::select_bundled_translation("en");
    adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    adapter.window.dispatch_event(WindowEvent::Resized {
        size: slint::LogicalSize::new(phys.0 as f32 / scale, phys.1 as f32 / scale),
    });
    ui.global::<Theme>().set_device_scale(scale);
    // `FALCON_LOOK_UNDER=1`: the stage's picture under the bars (`stage-under-on`), to compare with it off.
    ui.set_stage_under_on(std::env::var("FALCON_LOOK_UNDER").as_deref() == Ok("1"));
    // A4: `FALCON_LOOK_OLD_BADGE=1` draws the badges on a picture with the fill they had before (`badge-bg`), so the
    // frames can be compared with an earlier build's: with it, nothing else in them may differ.
    if std::env::var("FALCON_LOOK_OLD_BADGE").as_deref() == Ok("1") {
        ui.global::<Theme>().set_photo_badge(slint::Color::from_argb_u8(0xcc, 0x0a, 0x0a, 0x0a));
    }
    // What a folder of photos looks like to the window: a photo, the filmstrip, the grid's live rows.
    ui.set_empty_state(false);
    ui.set_count_all(60);
    ui.set_cur_idx(4);
    ui.set_photo_ready(true);
    ui.set_photo(picture(1500, 1000, 1));
    ui.set_region_photo(picture(900, 700, 2));
    ui.set_region_u0(0.18);
    ui.set_region_v0(0.11);
    ui.set_region_u1(0.83);
    ui.set_region_v1(0.94);
    ui.set_photo_a(picture(1500, 1000, 3));
    ui.set_photo_b(picture(1000, 1500, 4));
    ui.set_cmp_aspect_a(1.5);
    ui.set_cmp_aspect_b(1000.0 / 1500.0);
    ui.set_region_photo_a(picture(800, 600, 5));
    ui.set_region_photo_b(picture(600, 800, 6));
    {
        let (u0, v0, u1, v1) = (0.2f32, 0.15f32, 0.85f32, 0.9f32);
        ui.set_region_a_u0(u0);
        ui.set_region_a_v0(v0);
        ui.set_region_a_u1(u1);
        ui.set_region_a_v1(v1);
        ui.set_region_b_u0(v0);
        ui.set_region_b_v0(u0);
        ui.set_region_b_u1(v1);
        ui.set_region_b_v1(u1);
    }
    ui.set_film(tiles(17, 0, 4));
    ui.set_film_offset_px(phys.0 as f32 / scale / 2.0 - 4.0 * 128.0 - 60.0);
    ui.set_grid_cols(3);
    ui.set_grid_items(tiles(60, 0, 4));
    ui.set_grid_virtual_h(20.0 * 88.0 + 8.0);
    ui.set_grid_win_y(0.0);
    ui.show().expect("show");
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: phys.0, height: phys.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    Rig { adapter, ui, target }
}

impl Rig {
    fn draw(&self, gpu: &Gpu, s: &State) -> Vec<u8> {
        self.draw_with(gpu, s, None)
    }

    /// A3c: `edge` = the edge's wiring and whether it is on for this frame (as `glass_trial::Glass::frame_edge`, run
    /// before every frame, and its end after).
    fn draw_with(&self, gpu: &Gpu, s: &State, edge: Option<(&EdgeRun, bool)>) -> Vec<u8> {
        let ui = &self.ui;
        ui.set_img_aspect(s.aspect);
        ui.set_zoom(s.zoom);
        ui.set_pan_x(s.pan.0);
        ui.set_pan_y(s.pan.1);
        ui.set_region_active(s.region && !s.compare);
        ui.set_region_a_active(s.region && s.compare);
        ui.set_region_b_active(s.region && s.compare);
        ui.set_grid_open(s.grid);
        ui.set_film_visible(s.film);
        ui.set_compare(s.compare);
        ui.set_cmp_pan_fx(s.cmp_pan.0);
        ui.set_cmp_pan_fy(s.cmp_pan.1);
        ui.set_immersive(s.immersive);
        ui.set_mac_experiment_host(s.mac_host);
        ui.set_native_toolbar_inset(38.0);
        // Three frames with the clock moved a minute between them: every animation a state change starts has
        // ended by the last one (an animation starts when its property is first read, which is in a frame).
        let mut frame = Vec::new();
        for _ in 0..3 {
            ui.set_grid_vp_y(-s.grid_scroll);
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
            slint::platform::update_timers_and_animations();
            if let Some((e, on)) = edge {
                e.before(&self.ui, on);
            }
            self.adapter.renderer.render_to_texture(&self.target).expect("render");
            if let Some((e, _)) = edge {
                e.after();
            }
            frame = read_rgba(gpu, &self.target);
        }
        frame
    }
}

/// Opens the confirm dialog of `kind` through its door, as the app does (the window's `confirm-ask`, which `rig` wires to
/// `confirm_dialog::ask`): the facts the lane wrote first give its words.
fn ask_confirm(ui: &MainWindow, kind: confirm_dialog::ConfirmKind) {
    ui.invoke_confirm_ask(kind as i32);
}

/// The confirm dialog's state of the window `rig` made last: a lane tells it the facts the app's features would tell it,
/// through the same commands (`confirm_dialog::State::tell_*`), before it opens a kind.
fn confirm_state() -> Rc<confirm_dialog::State> {
    CONFIRM.with(|c| c.borrow().clone()).expect("a rig made on this thread")
}

/// Saves or compares the complete RGBA buffer for a Library, soft-edge, panel, dialog or tooltip frame.
fn reference_frame(key: &str, pixels: &[u8]) {
    let name = format!("{key}.rgba");
    if let Some(dir) = std::env::var_os("FALCON_LOOK_LANE_OUT") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("reference output folder");
        std::fs::write(dir.join(&name), pixels).expect("write reference frame");
    }
    if let Some(dir) = std::env::var_os("FALCON_LOOK_LANE_REF") {
        let path = std::path::PathBuf::from(dir).join(&name);
        let reference = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert!(reference == pixels, "{name}: frame differs from reference");
    }
}

fn main() {
    #[cfg(windows)]
    if std::env::var_os("FALCON_SHADER_PROOF").is_some() {
        stage_look_shaders::run();
        return;
    }
    // LAG4: the first-use lane, on the backend `FALCON_LOOK_FIRSTUSE_BACKEND` names (`vulkan`, `dx12` with the FXC
    // compiler the package ships stages of; unset: the adapter the other lanes get).
    if let Ok(look) = std::env::var("FALCON_LOOK_FIRSTUSE") {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        match std::env::var("FALCON_LOOK_FIRSTUSE_BACKEND").as_deref() {
            Ok("vulkan") => desc.backends = wgpu::Backends::VULKAN,
            Ok("dx12") => {
                desc.backends = wgpu::Backends::DX12;
                desc.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
            }
            _ => {}
        }
        let Some(gpu) = gpu_on(desc) else {
            println!("stage_look: SKIP (no GPU adapter)");
            return;
        };
        slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("platform");
        let failures = stage_look_firstuse::run(&gpu, &look);
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} failures", failures.len());
        return;
    }
    let Some(gpu) = gpu() else {
        println!("stage_look: SKIP (no GPU adapter)");
        return;
    };
    slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("platform");
    // The lag round: `FALCON_LOOK_UPSTREAM_TEXTURES=1` draws every lane with a texture for each element's picture and
    // every shadow blurred when made, as before the shared pictures and the kept shadow masks.
    if std::env::var("FALCON_LOOK_UPSTREAM_TEXTURES").as_deref() == Ok("1") {
        i_slint_renderer_femtovg::set_shared_pictures(false);
        i_slint_renderer_femtovg::set_shadow_masks(false);
    }
    if std::env::var("FALCON_LOOK_SCISSOR").as_deref() == Ok("1") {
        stage_look_panel::check_scissors(&gpu);
        return;
    }
    // Focused generated Library-on frame proof; the full EDGE lane also includes it.
    if std::env::var("FALCON_LOOK_ROLL").as_deref() == Ok("1") {
        let edge = stage_look_edge::EdgeRun::new(&gpu.device, &gpu.queue, false);
        let failures = stage_look_roll::run(&gpu, &edge);
        assert!(failures.is_empty(), "{failures:?}");
        return;
    }
    // `FALCON_LOOK_DIALOG=<name>`: one dialog on its glass alone (`stage_look_panel.rs`, `walk_dialog`; `wel`, `abt`, ...),
    // a quicker run while working; it prints the walk's lines.
    if let Ok(d) = std::env::var("FALCON_LOOK_DIALOG") {
        let failures = stage_look_panel::walk_dialog(&gpu, &d);
        assert!(failures.is_empty(), "{failures:?}");
        return;
    }
    // `FALCON_LOOK_REVIEW=<folder>`: the photo view's Review panel over a long list, at rest, in its middle and at its end,
    // pictures only (`stage_look_review.rs`); `FALCON_LOOK_REVIEW_COST=1`: what one frame of it costs, printed.
    if let Some(o) = std::env::var_os("FALCON_LOOK_REVIEW") {
        let failures = stage_look_review::run(&gpu, std::path::Path::new(&o));
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: the Review panel over a long list, its frames written");
        return;
    }
    // `FALCON_LOOK_LIBREVIEW=<folder>`: the Review panel over the Library, pictures and the lane's checks
    // (`stage_look_libreview.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_LIBREVIEW") {
        let failures = stage_look_libreview::run(&gpu, std::path::Path::new(&o));
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: the Review panel over the Library, its frames written");
        return;
    }
    // `FALCON_LOOK_LGLASS_COST=1`: the Library's glass over the moving roll, its cost (`stage_look_lglass.rs`).
    if std::env::var("FALCON_LOOK_LGLASS_COST").as_deref() == Ok("1") {
        stage_look_lglass::cost(&gpu);
        println!("stage_look: the Library's glass measured");
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_LGLASS_SHEET") {
        stage_look_lglass::sheet(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_LGLASS2_SHEET") {
        stage_look_lglass2::sheet(&gpu, std::path::Path::new(&o));
        return;
    }
    if let (Some(o), Some(d)) = (std::env::var_os("FALCON_LOOK_LAG12_SHEET"), std::env::var_os("FALCON_LOOK_LAG12_COST")) {
        stage_look_lag12::sheet(&gpu, std::path::Path::new(&d), std::path::Path::new(&o));
        return;
    }
    if let (Some(o), Some(d)) = (std::env::var_os("FALCON_LOOK_LAG12_SEQ"), std::env::var_os("FALCON_LOOK_LAG12_COST")) {
        stage_look_lag12::sequence(&gpu, std::path::Path::new(&d), std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_LAG12_COST") {
        stage_look_lag12::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_ROWARROWS") {
        stage_look_rowmenu::arrows(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_ROWMENU") {
        stage_look_rowmenu::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_OVERVIEW") {
        stage_look_overview::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_FRONTPAGE") {
        stage_look_frontpage::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_PANEL24_SHEET") {
        stage_look_panel24::sheet(&gpu, std::path::Path::new(&o));
        return;
    }
    if std::env::var("FALCON_LOOK_LAG10_COST").as_deref() == Ok("1") {
        stage_look_lag10::run(&gpu);
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_PANEL24_COST") {
        stage_look_panel24::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if std::env::var("FALCON_LOOK_PICTURES").as_deref() == Ok("1") {
        stage_look_pictures::run(&gpu);
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_LAG11_SLIDE") {
        stage_look_lag11::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if std::env::var_os("FALCON_LOOK_LAG13_SLIDE").is_some() {
        stage_look_lag13::run(&gpu);
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_FOLDERS") {
        stage_look_folders::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if std::env::var("FALCON_LOOK_GOTO_INKS").as_deref() == Ok("1") {
        stage_look_goto::inks(&gpu);
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_GOTO") {
        stage_look_goto::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_PINS") {
        stage_look_pins::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_BAR") {
        stage_look_bar::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_FIX21B") {
        stage_look_fix21b::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_MARKS") {
        stage_look_marks::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_NOTICES") {
        stage_look_notices::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_GLASSEFF") {
        stage_look_glasseff::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_GLASSSWITCH") {
        stage_look_glasseff::run_look_cards(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_SOFTEDGE") {
        stage_look_softedge::run(&gpu, std::path::Path::new(&o));
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_LGLASS3_LISTS") {
        stage_look_lglass2::lists(&gpu, std::path::Path::new(&o));
        return;
    }
    // `FALCON_LOOK_ULTRAUI=<folder>`: the browse-speed panel's Ultrafast switch and Fast View's three Detail cells in both
    // looks over the test photo (`stage_look_ultraui.rs`); pictures only.
    if let Some(o) = std::env::var_os("FALCON_LOOK_ULTRAUI") {
        stage_look_ultraui::run(&gpu, std::path::Path::new(&o));
        return;
    }
    // `FALCON_LOOK_SETMEMORY=<folder>`: Settings reopens where it was left, in its first drawn frame
    // (`stage_look_setmemory.rs`); it writes its frames there.
    if let Some(o) = std::env::var_os("FALCON_LOOK_SETMEMORY") {
        let failures = stage_look_setmemory::run(&gpu, std::path::Path::new(&o));
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: Settings reopened where it was left, every check passed");
        return;
    }
    if std::env::var("FALCON_LOOK_REVIEW_COST").as_deref() == Ok("1") {
        stage_look_review::cost(&gpu);
        return;
    }
    // `FALCON_LOOK_B4EDGE=<folder>`: the corner surfaces' distance to the filmstrip and the bars with no photo under
    // them (`stage_look_b4edge.rs`), alone; it writes its frames there.
    if let Some(o) = std::env::var_os("FALCON_LOOK_B4EDGE") {
        let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
        let failures = stage_look_b4edge::run(&gpu, &edge, std::path::Path::new(&o));
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: the B4 edge lane, every check passed");
        return;
    }
    // `FALCON_LOOK_FADE_EDGE=<folder>`: the row that the big panels' list fade covers the list's edge columns and its
    // last row, alone (`stage_look_panel.rs`, `fade_edge`); it writes its frames there.
    // `FALCON_LOOK_TOP_FADE=<folder>`: the soft top edge of the big panels' lists (`stage_look_topfade.rs`), alone; it
    // writes its frames there.
    if let Some(o) = std::env::var_os("FALCON_LOOK_TOP_FADE") {
        let failures = stage_look_topfade::run(&gpu, std::path::Path::new(&o));
        assert!(failures.is_empty(), "{failures:?}");
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_FADE_EDGE") {
        let failures = stage_look_panel::fade_edge(&gpu, std::path::Path::new(&o));
        assert!(failures.is_empty(), "{failures:?}");
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_MENUS") {
        stage_look_shapes::menus(&gpu, std::path::Path::new(&o));
        println!("stage_look: every list-like menu written");
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_SHAPES") {
        let failures = stage_look_shapes::run(&gpu, std::path::Path::new(&o));
        assert!(failures.is_empty(), "{} checks failed:
{}", failures.len(), failures.join("
"));
        println!("stage_look: the shapes' evidence set written");
        return;
    }
    // `FALCON_LOOK_PASSES=1`: the render passes of the window's states, pinned (`stage_look_passes.rs`), and nothing else.
    if std::env::var("FALCON_LOOK_PASSES").as_deref() == Ok("1") {
        let failures = stage_look_passes::run(&gpu);
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        return;
    }
    // `FALCON_LOOK_ANYPAIR=<folder>`: Compare of two far-apart chosen photos, the strip and grid three ways, pictures only
    // (`stage_look_divider::anypair`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_ANYPAIR") {
        stage_look_divider::anypair(&gpu, std::path::Path::new(&o));
        i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        println!("stage_look: the anypair pictures written");
        return;
    }
    // `FALCON_LOOK_DIVIDER=<folder>`: the filmstrip's folder divider, pictures only (`stage_look_divider.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_DIVIDER") {
        let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
        stage_look_divider::run(&gpu, &edge, std::path::Path::new(&o));
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        println!("stage_look: the divider's pictures written");
        return;
    }
    // `FALCON_LOOK_HOVER=<folder>`: the Library's hovered tile, pictures and the lift's corner (`stage_look_hover.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_HOVER") {
        let failures = stage_look_hover::run(&gpu, std::path::Path::new(&o));
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: the hovered tile's pictures written, its lift reaches the round corner in the new glass");
        return;
    }
    // `FALCON_LOOK_B5MARKS=<folder>`: the roll tile's mark badges beside the grid tile's (`stage_look_b5marks.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_B5MARKS") {
        stage_look_b5marks::run(&gpu, std::path::Path::new(&o));
        println!("stage_look: the B5 marks' pictures written");
        return;
    }
    // `FALCON_LOOK_TBNAV=<folder>`: Back and Forward in the title bar, the owner's sheet (`stage_look_tbways::nav`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_TBNAV") {
        stage_look_tbways::nav(&gpu, std::path::Path::new(&o));
        return;
    }
    // `FALCON_LOOK_TBNUMS=<folder>`: the three numbers at a narrow window, the owner's sheet (`stage_look_tbways::nums`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_TBNUMS") {
        stage_look_tbways::nums(&gpu, std::path::Path::new(&o));
        return;
    }
    // `FALCON_LOOK_PATHCRASH=1`: legacy blur's title bar draws a shortened one-line path, reached each of the four ways a
    // person can, with no panic (`stage_look_tbways::pathcrash`).
    if std::env::var("FALCON_LOOK_PATHCRASH").as_deref() == Ok("1") {
        let failures = stage_look_tbways::pathcrash(&gpu);
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} of the four ways failed", failures.len());
        println!("stage_look: legacy blur's shortened one-line path drawn all four ways, no panic");
        return;
    }
    // `FALCON_LOOK_TBWAYS=<folder>`: the title bar's ways, its row and the M3 icons, and each way's frame time (`stage_look_tbways.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_TBWAYS") {
        stage_look_tbways::run(&gpu, std::path::Path::new(&o));
        println!("stage_look: the title bar's ways written");
        return;
    }
    // `FALCON_LOOK_TBHIDDEN=1`: the row of folders is decided before a frame draws it, and the title bar's hidden
    // measurers cost nothing a frame (`stage_look_tbways::hidden`); `FALCON_LOOK_TBHIDDEN_FRAMES=<folder>` also writes the
    // frames of its photo steps.
    if std::env::var("FALCON_LOOK_TBHIDDEN").as_deref() == Ok("1") {
        let frames = std::env::var_os("FALCON_LOOK_TBHIDDEN_FRAMES");
        let failures = stage_look_tbways::hidden(&gpu, frames.as_deref().map(std::path::Path::new));
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: the title bar's row and hidden measurers: every frame settled and clean");
        return;
    }
    // `FALCON_LOOK_STRIP=<folder>`: an empty folder draws nothing of the earlier photo (`stage_look_strip.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_STRIP") {
        let failures = stage_look_strip::run(&gpu, std::path::Path::new(&o));
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        return;
    }
    // `FALCON_LOOK_B5PICK=<folder>`: the chosen and the rejected roll tile beside the grid's (`stage_look_b5pick.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_B5PICK") {
        stage_look_b5pick::run(&gpu, std::path::Path::new(&o), &[stage_look_b5pick::PART_A, stage_look_b5pick::PART_C].concat());
        println!("stage_look: the B5 choosing pictures written");
        return;
    }
    // `FALCON_LOOK_B5MENU=<folder>`: the photo menu on a roll tile beside the grid tile's (`stage_look_b5menu.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_B5MENU") {
        stage_look_b5menu::run(&gpu, std::path::Path::new(&o));
        println!("stage_look: the B5 menu's pictures written");
        return;
    }
    // `FALCON_LOOK_LOOKS=<folder>`: the menus, the dialogs and the big panels in both looks, each surface's inks on its
    // own glass only, the look arriving whole in one frame (`stage_look_looks.rs`); it writes its frames there.
    if let Some(o) = std::env::var_os("FALCON_LOOK_LOOKS") {
        let failures = stage_look_looks::run(&gpu, std::path::Path::new(&o));
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: both looks' menus, dialogs and big panels written, every check passed");
        return;
    }
    // `FALCON_LOOK_ORDER=<folder>`: the counter's order icon and the Sort menu's order rows, pictures only
    // (`stage_look_order.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_ORDER") {
        stage_look_order::run(&gpu, std::path::Path::new(&o));
        println!("stage_look: the order's pictures written");
        return;
    }
    // `FALCON_LOOK_FULLBAR=<folder>`: the Library in the full view, the bottom bar hidden and shown, pictures only
    // (`stage_look_fullbar.rs`).
    // `FALCON_LOOK_FTGAP=<folder>`: the bottom bar alone, its Folder | Timeline switch at rest and with the pointer on
    // Timeline, pictures only (`stage_look_ftgap.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_FTGAP") {
        stage_look_ftgap::run(&gpu, std::path::Path::new(&o));
        println!("stage_look: the bottom bar's pictures written");
        return;
    }
    // `FALCON_LOOK_TIMELINE=<folder>`: the Library in Timeline, its bar, note and reading line, pictures only
    // (`stage_look_timeline.rs`).
    // `FALCON_LOOK_GROUPS=<folder>`: the Library's Folder groups, their hint, tooltip, expansion and floating heading,
    // pictures only (`stage_look_groups.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_GROUPS") {
        stage_look_groups::run(&gpu, std::path::Path::new(&o));
        println!("stage_look: the groups' pictures written");
        return;
    }
    // `FALCON_LOOK_HEADSPACE=<folder>`: the spacing of the Library's headings at 3840 x 2160, 150 %, pictures only
    // (`stage_look_headspace.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_HEADSPACE") {
        stage_look_headspace::run(&gpu, std::path::Path::new(&o));
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        println!("stage_look: the headings' spacing pictures written");
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_TIMELINE") {
        stage_look_timeline::run(&gpu, std::path::Path::new(&o));
        println!("stage_look: the timeline's pictures written");
        return;
    }
    // `FALCON_LOOK_CARDS=<folder>`: the timeline's cards, their label rows and the pointer on a card, pictures only
    // (`stage_look_cards.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_CARDS") {
        stage_look_cards::run(&gpu, std::path::Path::new(&o));
        println!("stage_look: the cards' pictures written");
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_FULLBAR") {
        stage_look_fullbar::run(&gpu, std::path::Path::new(&o));
        println!("stage_look: the full view's pictures written");
        return;
    }
    // `FALCON_LOOK_EDGES=<folder>`: the Library's two side edges at Small, Medium and Large, the scroll bar 4 px in and on
    // the window's edge (`FALCON_LOOK_EDGES_MODE=before`: the layout of before 27 November 2026), pictures only
    // (`stage_look_edges.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_EDGES") {
        stage_look_edges::run(&gpu, std::path::Path::new(&o));
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        println!("stage_look: the edges' pictures written");
        return;
    }
    // `FALCON_LOOK_SEG=<folder>`: the title bar's switch and Library button, and the Library's right edge with its scroll
    // bar, pictures only (`stage_look_seg.rs`).
    // `FALCON_LOOK_LEAF=<folder>`: the title bar's Eco leaf beside the cache bar and alone (`stage_look_leaf.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_LEAF") {
        let edge = stage_look_edge::EdgeRun::new(&gpu.device, &gpu.queue, false);
        stage_look_leaf::run(&gpu, &edge, std::path::Path::new(&o));
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        println!("stage_look: the leaf's pictures written");
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_SEG") {
        let edge = stage_look_edge::EdgeRun::new(&gpu.device, &gpu.queue, false);
        stage_look_seg::run(&gpu, &edge, std::path::Path::new(&o));
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        println!("stage_look: the seg pictures written");
        return;
    }
    if let Some(o) = std::env::var_os("FALCON_LOOK_BADGES") {
        let failures = stage_look_badges::run(&gpu, std::path::Path::new(&o));
        assert!(failures.is_empty(), "{failures:?}");
        return;
    }
    // `FALCON_LOOK_SWITCH=<folder>`: the switch's and the Library button's icons exactly centred (`stage_look_switch.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_SWITCH") {
        let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
        let failures = stage_look_switch::run(&gpu, &edge, std::path::Path::new(&o));
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: the switch's icons, every one exactly centred");
        return;
    }
    // `FALCON_LOOK_RIM=<folder>`: the four seg sliders' tracks, no line on them, one distance by run length
    // (`stage_look_rim.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_RIM") {
        let failures = stage_look_rim::run(&gpu, std::path::Path::new(&o));
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: the four sliders' tracks, no line, one distance");
        return;
    }
    // `FALCON_LOOK_FIX61=<folder>`: legacy blur, the Review tile's caption over its shadow and the filmstrip's divider at
    // its design top (`stage_look_fix61.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_FIX61") {
        let failures = stage_look_fix61::run(&gpu, std::path::Path::new(&o));
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: legacy blur, the Review tile's caption over its shadow, the divider at its design top");
        return;
    }
    // `FALCON_LOOK_SEAM=<folder>`: a framed tile's corners, frame and picture only (`stage_look_seam.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_SEAM") {
        let failures = stage_look_seam::run(&gpu, std::path::Path::new(&o));
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: every framed tile's corners, frame and picture only");
        return;
    }
    // `FALCON_LOOK_PILL=<folder>`: the small switch's four users and what later parts add (`stage_look_pill.rs`).
    if let Some(o) = std::env::var_os("FALCON_LOOK_PILL") {
        let failures = stage_look_pill::run(&gpu, std::path::Path::new(&o));
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: every check of the small switch's lane passed");
        return;
    }
    // `FALCON_LOOK_GLASSPICS=<folder>`: the glass pictures and the dark-glass pills no other lane draws, both looks
    // (`stage_look_glasspics.rs`), pictures only.
    if let Some(o) = std::env::var_os("FALCON_LOOK_GLASSPICS") {
        stage_look_glasspics::run(&gpu, std::path::Path::new(&o));
        println!("stage_look: the glass pictures written");
        return;
    }
    // `FALCON_LOOK_ALONE=1`: the Library alone (`stage_look_alone.rs`), and nothing else.
    if std::env::var("FALCON_LOOK_ALONE").as_deref() == Ok("1") {
        let edge = EdgeRun::new(&gpu.device, &gpu.queue, false);
        let failures = stage_look_alone::run(&gpu, &edge);
        i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
        i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
        for f in &failures {
            println!("DIFFERS {f}");
        }
        assert!(failures.is_empty(), "{} checks failed", failures.len());
        println!("stage_look: the Library alone, every frame as it must be");
        return;
    }
    let out = std::env::var_os("FALCON_LOOK_OUT").map(std::path::PathBuf::from);
    let reference =std::env::var_os("FALCON_LOOK_REF").map(std::path::PathBuf::from);
    if let Some(o) = &out {
        std::fs::create_dir_all(o).expect("FALCON_LOOK_OUT");
    }
    // The tipgeom rig's 1200 x 800 window at every scale the owner's Windows offers in steps of a quarter, and a
    // window whose physical size does not divide by the scale (its logical height is not a whole number).
    let mut sizes: Vec<(f32, (u32, u32))> = [1.0f32, 1.25, 1.5, 1.75, 2.0]
        .iter()
        .map(|&s| (s, ((1200.0 * s) as u32, (800.0 * s) as u32)))
        .collect();
    sizes.push((1.25, (1501, 1003)));
    sizes.push((1.75, (2203, 1517)));
    let mut hashes = String::new();
    let mut failures = vec![];
    let mut drawn = 0;
    // A3c: the hashes of the edge-off frames another build drew (the frames themselves are not kept).
    let want_hashes: Option<std::collections::HashMap<String, String>> = std::env::var_os("FALCON_LOOK_HASHES").map(|p| {
        std::fs::read_to_string(p)
            .expect("FALCON_LOOK_HASHES")
            .lines()
            .filter_map(|l| l.split_once(' ').map(|(k, v)| (k.to_string(), v.trim().to_string())))
            .collect()
    });
    let tiles_out = std::env::var_os("FALCON_LOOK_TILES").map(std::path::PathBuf::from);
    let tiles_ref: Option<std::collections::HashMap<String, Vec<u32>>> =
        std::env::var_os("FALCON_LOOK_TILES_REF").map(|p| tiles::read(&std::fs::read(p).expect("FALCON_LOOK_TILES_REF")));
    let mut tiles_all = Vec::new();
    let edge_mode = std::env::var("FALCON_LOOK_EDGE").as_deref() == Ok("1");
    // A10: the edge rule (see the file's head).
    let edge_ref = std::env::var_os("FALCON_LOOK_EDGE_REF").map(std::path::PathBuf::from);
    let edge_exact: Vec<f32> = std::env::var("FALCON_LOOK_EDGE_REF_EXACT").unwrap_or_default().split(',').filter_map(|v| v.trim().parse().ok()).collect();
    let cost_mode = std::env::var("FALCON_LOOK_COST").as_deref() == Ok("1");
    for &(scale, phys) in &sizes {
        let r = rig(&gpu, scale, phys);
        // Job 3 of 18 November 2026: how many pipelines one renderer (a size's window) compiles for every state; the
        // vendored renderer keeps each for its whole life (`vendor/femtovg/FALCON-CHANGES.md`). Printed only.
        let compiled = i_slint_renderer_femtovg::femtovg::renderer::WGPURenderer::pipelines_compiled();
        for s in states() {
            let frame = r.draw(&gpu, &s);
            drawn += 1;
            let key = format!("{}x{}@{}-{}", phys.0, phys.1, scale, s.name);
            assert_eq!(frame.len(), (phys.0 * phys.1 * 4) as usize);
            hashes += &format!("{key} {:016x}\n", fnv(&frame));
            if let Some(w) = &want_hashes {
                match w.get(&key) {
                    Some(h) if *h == format!("{:016x}", fnv(&frame)) => {}
                    Some(h) => failures.push(format!("{key}: hash {:016x}, the other build's {h}", fnv(&frame))),
                    None => failures.push(format!("{key}: not in FALCON_LOOK_HASHES")),
                }
            }
            if let Some(o) = &out {
                std::fs::write(o.join(format!("{key}.rgba")), &frame).expect("write a frame");
            }
            if let Some(er) = &edge_ref {
                match std::fs::read(er.join(format!("{key}.rgba"))) {
                    Ok(old) if old.len() == frame.len() => {
                        let exact = edge_exact.iter().any(|&e| (e - scale).abs() < 1e-3);
                        if let Some(f) = edge_rule(&key, &old, &frame, phys, exact) {
                            failures.push(f);
                        }
                    }
                    _ => failures.push(format!("{key}: no frame of its size in FALCON_LOOK_EDGE_REF")),
                }
            }
            if tiles_out.is_some() || tiles_ref.is_some() {
                let t = tiles::of(&frame, phys);
                if let Some(r) = &tiles_ref {
                    match r.get(&key) {
                        Some(want) => tiles::report(&key, want, &t, phys),
                        None => println!("TILES {key}: not in FALCON_LOOK_TILES_REF"),
                    }
                }
                tiles::push(&mut tiles_all, &key, &t);
            }
            if let Some(rf) = &reference {
                let Ok(want) = std::fs::read(rf.join(format!("{key}.rgba"))) else {
                    failures.push(format!("{key}: no reference frame"));
                    continue;
                };
                if want != frame {
                    let diff: Vec<usize> = (0..frame.len() / 4).filter(|&p| want[p * 4..p * 4 + 4] != frame[p * 4..p * 4 + 4]).collect();
                    let first: Vec<String> = diff
                        .iter()
                        .take(6)
                        .map(|&p| format!("({},{}) {:?}->{:?}", p as u32 % phys.0, p as u32 / phys.0, &want[p * 4..p * 4 + 4], &frame[p * 4..p * 4 + 4]))
                        .collect();
                    failures.push(format!("{key}: {} pixels differ, first {}", diff.len(), first.join(" ")));
                }
            }
        }
        println!(
            "stage_look: {}x{}@{}: the renderer compiled {} pipelines for its {} states",
            phys.0,
            phys.1,
            scale,
            i_slint_renderer_femtovg::femtovg::renderer::WGPURenderer::pipelines_compiled() - compiled,
            states().len()
        );
        r.ui.hide().ok();
    }
    if let Some(o) = &out {
        std::fs::write(o.join("hashes.txt"), &hashes).expect("write the hashes");
    }
    if let Some(p) = &tiles_out {
        std::fs::write(p, &tiles_all).expect("write the tile hashes");
    }
    // A4: the badges on a picture and the tooltip in glass, measured.
    if std::env::var("FALCON_LOOK_A4").as_deref() == Ok("1") {
        failures.extend(stage_look_a4::badges(&gpu));
        failures.extend(stage_look_a4::tooltips(&gpu));
    }
    if std::env::var("FALCON_LOOK_A4_COST").as_deref() == Ok("1") {
        stage_look_a4::cost(&gpu);
    }
    // A3c: the soft edge, by the app's own wiring.
    let timestamps = gpu.device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let edge = EdgeRun::new(&gpu.device, &gpu.queue, timestamps);
    if edge_mode {
        failures.extend(edge_proof::run(&gpu, &edge, &sizes));
    } else if !cost_mode {
        // The smoke test: one state with the edge on draws all three bands.
        let r = rig(&gpu, 1.5, (1800, 1200));
        edge.attach(&r.ui);
        let s = states().into_iter().find(|s| s.name == "zoom-grid").expect("zoom-grid");
        let _ = r.draw_with(&gpu, &s, Some((&edge, true)));
        let f = edge.edge.borrow().frame.clone();
        assert_eq!(f.drawn, [true, true, true], "the edge's three bands draw ({:?})", f.failed);
        r.ui.hide().ok();
        println!("stage_look: the soft edge drew its three bands (smoke)");
    }
    if cost_mode {
        edge_proof::cost(&gpu, &edge);
    }
    // The fewer-passes job: the window's passes, pinned (after every other frame of this run, on a rig of its own).
    if !edge_mode && !cost_mode {
        failures.extend(stage_look_passes::run(&gpu));
    }
    i_slint_renderer_femtovg::backdrop::clear_backdrop_hook();
    i_slint_renderer_femtovg::backdrop::set_window_corner_erase(None);
    print!("{hashes}");
    println!("stage_look: {drawn} frames drawn{}", if reference.is_some() { ", compared byte for byte" } else { "" });
    if !failures.is_empty() {
        for f in &failures {
            println!("DIFFERS {f}");
        }
        panic!("{} checks failed", failures.len());
    }
}

/// A2c: hashes of a frame's 8 x 8 device-pixel tiles, row by row, and their file (per frame: the key's length, the key,
/// the tile count, the hashes; little-endian).
mod tiles {
    const T: u32 = 8;

    pub fn of(frame: &[u8], phys: (u32, u32)) -> Vec<u32> {
        let (tw, th) = (phys.0.div_ceil(T), phys.1.div_ceil(T));
        let mut out = vec![0x811c_9dc5u32; (tw * th) as usize];
        for y in 0..phys.1 {
            for x in 0..phys.0 {
                let i = ((y / T) * tw + x / T) as usize;
                let p = ((y * phys.0 + x) * 4) as usize;
                for b in &frame[p..p + 4] {
                    out[i] = (out[i] ^ u32::from(*b)).wrapping_mul(0x0100_0193);
                }
            }
        }
        out
    }

    pub fn push(all: &mut Vec<u8>, key: &str, t: &[u32]) {
        all.extend((key.len() as u32).to_le_bytes());
        all.extend(key.as_bytes());
        all.extend((t.len() as u32).to_le_bytes());
        for h in t {
            all.extend(h.to_le_bytes());
        }
    }

    pub fn read(b: &[u8]) -> std::collections::HashMap<String, Vec<u32>> {
        let mut m = std::collections::HashMap::new();
        let mut i = 0;
        let u = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
        while i < b.len() {
            let n = u(i);
            let key = String::from_utf8(b[i + 4..i + 4 + n].to_vec()).expect("a key");
            i += 4 + n;
            let c = u(i);
            i += 4;
            m.insert(key, (0..c).map(|k| u(i + 4 * k) as u32).collect());
            i += 4 * c;
        }
        m
    }

    /// Prints the device rectangle (x0, y0, x1, y1, end exclusive) covering the tiles that differ, and their count.
    pub fn report(key: &str, want: &[u32], got: &[u32], phys: (u32, u32)) {
        let tw = phys.0.div_ceil(T);
        if want.len() != got.len() {
            println!("TILES {key}: a different frame size");
            return;
        }
        let diff: Vec<u32> = (0..got.len() as u32).filter(|&i| want[i as usize] != got[i as usize]).collect();
        if diff.is_empty() {
            println!("TILES {key}: identical");
            return;
        }
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for i in &diff {
            let (tx, ty) = (i % tw, i / tw);
            x0 = x0.min(tx * T);
            y0 = y0.min(ty * T);
            x1 = x1.max(((tx + 1) * T).min(phys.0));
            y1 = y1.max(((ty + 1) * T).min(phys.1));
        }
        println!("TILES {key}: {} tiles differ, within ({x0}, {y0}) .. ({x1}, {y1})", diff.len());
    }
}

/// A3c: the edge proof's frames and checks (the comparisons are in memory; nothing is written but the report).
mod edge_proof {
    use super::stage_look_edge::{self as sle, soft_edge_wire, EdgeRun, Pic};
    use super::*;
    use soft_edge_wire::Band;

    /// A3e: the largest difference allowed between Slint's drawing of the photo right after the side band and the band's
    /// own picture there (the two samplers' rounding: 2 measured at the start of A3e).
    const SEAM_MAX: u8 = 3;

    fn diff(a: &[u8], b: &[u8], i: usize) -> u8 {
        (0..3).map(|c| a[i * 4 + c].abs_diff(b[i * 4 + c])).max().unwrap_or(0)
    }

    /// The frames a band reference is computed for: the plan's 100, 150 and 200 % at 1200 x 800, the states with the
    /// three bands over the photo, over the grid's tiles and over Compare's halves, and with the filmstrip hidden.
    fn referenced(scale: f32, phys: (u32, u32), name: &str) -> bool {
        [1.0f32, 1.5, 2.0].contains(&scale)
            && phys == ((1200.0 * scale) as u32, (800.0 * scale) as u32)
            && ["zoom-grid", "compare-zoom-grid", "zoom-grid-nofilm", "fit-grid", "zoom"].contains(&name)
    }

    pub fn run(gpu: &Gpu, edge: &EdgeRun, sizes: &[(f32, (u32, u32))]) -> Vec<String> {
        let mut failures = vec![];
        let mut worst_ref = (0.0f64, 0.0f64);
        for &(scale, phys) in sizes {
            let r = rig(gpu, scale, phys);
            edge.attach(&r.ui);
            for s in states() {
                let key = format!("{}x{}@{}-{}", phys.0, phys.1, scale, s.name);
                // `FALCON_LOOK_ONLY=<part of a key>`: only those frames (a quicker rerun while working).
                if std::env::var("FALCON_LOOK_ONLY").is_ok_and(|f| !key.contains(&f)) {
                    continue;
                }
                // The edge-off frame of the same state with the new glass (the bars solid, the stage clipped:
                // the window when the real backdrop falls back). The edge-off window with legacy blur is the plain loop's.
                let off = r.draw_with(gpu, &s, Some((edge, false)));
                let on_allowed = !s.immersive && !s.mac_host;
                let refd = on_allowed && referenced(scale, phys, s.name);
                edge.edge.borrow_mut().capture = refd;
                let on = r.draw_with(gpu, &s, Some((edge, on_allowed)));
                reference_frame(&format!("edge-off-{key}"), &off);
                reference_frame(&format!("edge-on-{key}"), &on);
                edge.edge.borrow_mut().capture = false;
                let ef = edge.edge.borrow().frame.clone();
                if !ef.failed.is_empty() {
                    failures.push(format!("{key}: the edge failed: {:?}", ef.failed));
                }
                if !on_allowed {
                    // Fullscreen and the Mac's separate title bar: no edge, the frame is the edge-off frame.
                    if on != off {
                        failures.push(format!("{key}: with no edge allowed the frame changed"));
                    }
                    println!("EDGE {key}: no edge (fullscreen or the Mac's bar): identical");
                    continue;
                }
                let l = edge.edge.borrow().layout().expect("a layout with the edge on");
                let want_drawn = soft_edge_wire::BANDS.map(|b| l.rect(b).is_some());
                if ef.drawn != want_drawn {
                    failures.push(format!("{key}: bands drawn {:?}, the layout has {want_drawn:?}", ef.drawn));
                }
                let (w, h) = phys;
                // A7 batch 2 (C2): the title bar's shade below its band (to 103 px, drawn under the stage's controls) is
                // the band's too here; C2's own rows check it against the script.
                let rects: Vec<[u32; 4]> = soft_edge_wire::BANDS.iter().filter_map(|b| l.rect(*b)).chain(l.c2_rect()).collect();
                let in_band = |x: u32, y: u32| rects.iter().any(|r| x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]);
                // B4 (19 November 2026, part 1): with the edge on and the filmstrip shown the corner surfaces stand
                // `film-tile-top` lower (`float-bottom`): their old and new places, with their shadow's reach round them,
                // are not the edge-off frame's (their rectangles in stage px; the colour-space note's in window px).
                let ui = &r.ui;
                let moved: Vec<[f32; 4]> = if ui.get_float_lowered() {
                    let (sx, top, drop, m) = (ui.get_stage_x(), ui.get_content_top(), ui.get_float_inset() - ui.get_float_bottom(), 23.0);
                    let stage_geo = [
                        glass_registry::SceneHost::Raw.index(),
                        glass_registry::SceneHost::MagStub.index(),
                        glass_registry::GlassId::Info.index(),
                        glass_registry::GlassId::InfoStub.index(),
                        glass_registry::SceneHost::LeftPill.index(),
                        glass_registry::GlassId::RightPill.index(),
                    ]
                    .map(|row| stage_rect(ui, row));
                    let notes = [glass_registry::GlassId::NoteStage, glass_registry::GlassId::NoteFs].map(|id| glass_registry::report(ui, id).rect);
                    stage_geo
                        .iter()
                        .map(|g| (sx + g.x, top + g.y, g.w, g.h))
                        .chain(notes.iter().map(|n| (n.x, n.y, n.w, n.h)))
                        .filter(|g| g.2 > 0.0 && g.3 > 0.0)
                        .map(|(x, y, gw, gh)| [(x - m) * scale, (y - drop - m) * scale, (gw + 2.0 * m) * scale, (gh + drop + 2.0 * m) * scale])
                        .collect()
                } else {
                    Vec::new()
                };
                let in_moved = |x: u32, y: u32| moved.iter().any(|r| (x as f32) >= r[0] && (x as f32) < r[0] + r[2] && (y as f32) >= r[1] && (y as f32) < r[1] + r[3]);
                // 1. Outside every band (and the corner surfaces' places): as the edge-off frame.
                let (mut n_out, mut max_out, mut n_edge) = (0usize, 0u8, 0usize);
                for y in 0..h {
                    for x in 0..w {
                        if in_band(x, y) || in_moved(x, y) {
                            continue;
                        }
                        let d = diff(&on, &off, (y * w + x) as usize);
                        if d > 0 {
                            n_out += 1;
                            max_out = max_out.max(d);
                            if x == w - 1 || y == h - 1 || x == 0 || y == 0 {
                                n_edge += 1;
                            }
                        }
                    }
                }
                if n_out > n_edge || max_out > 1 {
                    failures.push(format!("{key}: outside the bands {n_out} pixels differ from the edge-off frame (largest {max_out}, {n_edge} on the window's edge)"));
                }
                // 2. The filmstrip's thumbnails (inside their 1 px anti-aliased rim) as drawn without the edge.
                let mut thumb = (0usize, 0usize);
                if s.film {
                    let sc = scale;
                    let off_x = r.ui.get_film_offset_px();
                    let y0 = (((h as f32 / scale - 102.0) + 11.0) * sc).ceil() as u32 + 1;
                    let y1 = (((h as f32 / scale - 102.0) + 91.0) * sc).floor() as u32 - 1;
                    for slot in 0..17 {
                        let x0 = ((off_x + slot as f32 * 128.0) * sc).ceil() as i64 + 1;
                        let x1 = ((off_x + slot as f32 * 128.0 + 120.0) * sc).floor() as i64 - 1;
                        // The thumbnail's rounded corners show what lies beneath it: their squares are left out.
                        let rc = (8.0 * sc).ceil() as i64;
                        for y in y0..y1.min(h) {
                            for x in x0.max(0)..x1.min(i64::from(w)) {
                                let (cx, cy) = (x - x0 < rc || x1 - 1 - x < rc, i64::from(y - y0) < rc || i64::from(y1 - 1 - y) < rc);
                                if cx && cy {
                                    continue;
                                }
                                let i = (y * w + x as u32) as usize;
                                // A7 (item 9, P3 B): where the photo does not fill the tile its fill is see-through on the
                                // soft edge (black 32 %, `Theme.tile-side`) and shows the band beneath: those pixels (the
                                // edge-off frame's solid `Theme.block`, and the pixels within 2 of them, which the photo's
                                // filtered edge shares at 125, 150 and 175 %) are left out; the photo's own pixels are
                                // compared as before.
                                let block = |j: usize| off[j * 4] == 0x26 && off[j * 4 + 1] == 0x26 && off[j * 4 + 2] == 0x26;
                                let near_fill = (-2i64..=2).any(|dy| {
                                    (-2i64..=2).any(|dx| {
                                        let (nx, ny) = (x + dx, i64::from(y) + dy);
                                        nx >= 0 && ny >= 0 && nx < i64::from(w) && ny < i64::from(h) && block((ny as u32 * w + nx as u32) as usize)
                                    })
                                });
                                // ...and the tile's frame width plus one real pixel from its edges (the current tile's 2 px frame
                                // insets the photo, whose filtered edge at 125, 150 and 175 % shares the now see-through fill).
                                let e = (2.0 * sc).ceil() as i64 + 1; // the tile's 2 px frame and one blended pixel
                                let rim = x < x0 + e || x > x1 - 1 - e || i64::from(y) < i64::from(y0) + e || i64::from(y) > i64::from(y1) - 1 - e;
                                if near_fill || rim {
                                    continue;
                                }
                                thumb.0 += 1;
                                if diff(&on, &off, i) > 0 {
                                    thumb.1 += 1;
                                }
                            }
                        }
                    }
                    if thumb.1 > 0 {
                        failures.push(format!("{key}: {} of {} filmstrip thumbnail pixels differ", thumb.1, thumb.0));
                    }
                }
                // 3. The title bar's marks: the pixels a mark covers wholly (exactly the marks' own colour, the brightest
                // grey the bar draws, in the edge-off frame) are the same; their anti-aliased rims show what lies
                // beneath (the band now, the bar's solid colour before). A7 (item 2; IC13 C): with the edge on the bar's
                // icons are the glass white (`Theme.icon-glass`), so a wholly covered mark pixel is that white there.
                let mut marks = (0usize, 0usize);
                let bar = (44.0 * scale) as u32;
                let grey = |i: usize| off[i * 4] == off[i * 4 + 1] && off[i * 4 + 1] == off[i * 4 + 2];
                let ink = (0..bar.min(h) * w).map(|i| i as usize).filter(|&i| grey(i)).map(|i| off[i * 4]).max().unwrap_or(0);
                // A7 (item 2): the pieces in the middle of the bar (`hudclip`, between the 286 px and 180 px reservations)
                // take the sketch's sizes and gaps with the edge on, so they lie elsewhere: only the two button groups.
                let (hud0, hud1) = ((286.0 * scale) as u32, w.saturating_sub((180.0 * scale) as u32));
                for i in (0..bar.min(h) * w).map(|i| i as usize) {
                    let x = i as u32 % w;
                    if x >= hud0 && x < hud1 {
                        continue;
                    }
                    if ink > 0x80 && grey(i) && off[i * 4] == ink {
                        marks.0 += 1;
                        // One level is a mark's edge pixel that is almost, not quite, covered: what lies beneath shows
                        // through by less than 1/255 of it (seen at 175 %: 232 -> 233 over a blue band).
                        let gl = r.ui.global::<Theme>().get_icon_glass();
                        let want = [gl.red(), gl.green(), gl.blue()];
                        if (0..3).any(|k| on[i * 4 + k].abs_diff(want[k]) > 1) {
                            marks.1 += 1;
                        }
                    }
                }
                if marks.1 > 0 {
                    failures.push(format!("{key}: {} of {} pixels inside the title bar's marks differ", marks.1, marks.0));
                }
                println!(
                    "EDGE {key}: outside the bands {n_out} differ (largest {max_out}, {n_edge} on the window's edge); thumbnails {}/{} differ; title-bar marks {}/{} differ; bands {:?}",
                    thumb.1, thumb.0, marks.1, marks.0, ef.drawn
                );
                if refd {
                    let refs = band_references(gpu, edge, &l, &on, &off, phys, &key, &mut failures);
                    for rd in refs {
                        worst_ref = (worst_ref.0.max(rd.max), worst_ref.1.max(rd.mean));
                    }
                }
            }
            r.ui.hide().ok();
        }
        println!("EDGE reference: largest {:.2} / mean {:.3} of 255 over every referenced band", worst_ref.0, worst_ref.1);
        // `FALCON_LOOK_EXTRA=<name>`: only the extra check of that name (a quicker rerun while working).
        let extra = std::env::var("FALCON_LOOK_EXTRA").ok();
        #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
        let checks: [(&str, fn(&Gpu, &EdgeRun) -> Vec<String>); 13] = [
            ("probe", probe),
            ("tone", tone),
            ("held", held),
            ("fade", fade),
            ("polls", polls),
            ("resize", resize),
            ("returning", returning),
            ("handles", handles),
            ("show", show_edge_under_controls),
            ("failing", failing),
            ("kept", kept),
            ("textured", textured),
            ("owed", owed),
        ];
        for (name, check) in checks {
            if extra.as_deref().is_none_or(|e| e == name) {
                failures.extend(check(gpu, edge));
            }
        }
        // A7 batch 2: C2's rows.
        if extra.as_deref().is_none_or(|e| e == "c2") {
            failures.extend(super::stage_look_c2::run(gpu, edge, sizes));
        }
        // A9: the thumbnails' edge.
        if extra.as_deref().is_none_or(|e| e == "tiles") {
            failures.extend(super::stage_look_tiles::run(gpu, edge));
        }
        // Library-on roll picture under the bands, and below the legacy title bar.
        if extra.as_deref().is_none_or(|e| e == "roll") {
            failures.extend(super::stage_look_roll::run(gpu, edge));
        }
        // A8: the dim behind a dialog.
        if extra.as_deref().is_none_or(|e| e == "dialogs") {
            failures.extend(super::stage_look_dialogs::run(gpu, edge, sizes));
        }
        // Last: it puts a hook of its own in the edge's place.
        if extra.as_deref().is_none_or(|e| e == "blocks") {
            failures.extend(super::stage_look_panel::run(gpu));
            // The fix of the lone rows' blocks: every block of the three big panels gets its glass.
            failures.extend(super::stage_look_panel::walk(gpu));
        }
        failures
    }

    /// A3e (RULINGS-A3 row 6): A BAND THAT COMES BACK TAKES ITS PHOTO'S TONE AT ONCE. Zoomed with the grid open, the
    /// tones settled; the filmstrip hidden (its band not drawn), the photo changed to one of another colour, and the
    /// shown bands' tones eased to it; then the filmstrip shown again: the filmstrip band's tone goes from the old
    /// photo's straight to the new one with the first mean that comes back (one step, the whole way), while the title
    /// bar's band, shown throughout, eased.
    /// FALSIFIER (run): drop the `Some(since) if frame >= since` arm in `EdgeGpu::collect`: the filmstrip band eases
    /// from the old photo's tone (its first step is a fifth of the way).
    fn returning(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        let r = rig(gpu, 1.5, (1800, 1200));
        edge.attach(&r.ui);
        let s = states().into_iter().find(|s| s.name == "zoom-grid").expect("zoom-grid");
        let _ = r.draw_with(gpu, &s, Some((edge, true)));
        let frame = || {
            CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
            slint::platform::update_timers_and_animations();
            edge.before(&r.ui, true);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            edge.after();
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            let _ = edge.edge.borrow_mut().collect(true);
            std::thread::sleep(Duration::from_millis(4));
        };
        let settle = || {
            let t0 = std::time::Instant::now();
            loop {
                let before = edge.edge.borrow().reads;
                frame();
                if (!edge.edge.borrow().easing() && edge.edge.borrow().reads == before) || t0.elapsed() > Duration::from_secs(5) {
                    break;
                }
            }
        };
        settle();
        r.ui.set_film_visible(false);
        settle();
        let old = edge.edge.borrow().tones[1].cur;
        let mut blue = SharedPixelBuffer::<Rgba8Pixel>::new(1500, 1000);
        blue.make_mut_slice().fill(Rgba8Pixel { r: 20, g: 60, b: 160, a: 255 });
        r.ui.set_photo(Image::from_rgba8(blue.clone()));
        r.ui.set_region_photo(Image::from_rgba8(blue));
        let top_steps = {
            let mut seen = vec![edge.edge.borrow().tones[0].cur];
            let t0 = std::time::Instant::now();
            loop {
                frame();
                let t = edge.edge.borrow().tones[0];
                seen.push(t.cur);
                if (t.settled() && seen.len() > 3) || t0.elapsed() > Duration::from_secs(5) {
                    break;
                }
            }
            seen.windows(2).filter(|w| w[0] != w[1]).count()
        };
        if edge.edge.borrow().tones[1].cur != old {
            failures.push("returning: the hidden filmstrip band's tone changed while it was not drawn".into());
        }
        r.ui.set_film_visible(true);
        let mut steps: Vec<[f32; 3]> = vec![old];
        for _ in 0..30 {
            frame();
            let c = edge.edge.borrow().tones[1].cur;
            if c != *steps.last().expect("one") {
                steps.push(c);
            }
        }
        let gap = |a: [f32; 3], b: [f32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0f32, f32::max);
        let last = *steps.last().expect("one");
        let first_step = steps.get(1).map_or(0.0, |s| gap(old, *s));
        println!(
            "EDGE-RETURN: the title bar's band eased in {top_steps} steps; the filmstrip's band came back from {old:?} to {last:?} ({:.3} away) with a first step of {first_step:.3}, {} changes in 30 frames",
            gap(old, last),
            steps.len() - 1
        );
        if top_steps < 3 {
            failures.push(format!("returning: the shown band did not ease ({top_steps} steps)"));
        }
        if gap(old, last) < 0.02 || first_step < 0.9 * gap(old, last) {
            failures.push(format!("returning: the filmstrip band's first step was {first_step:.3} of {:.3}", gap(old, last)));
        }
        r.ui.set_photo(picture(1500, 1000, 1));
        r.ui.set_region_photo(picture(900, 700, 2));
        r.ui.hide().ok();
        failures
    }

    /// A3e (RULINGS-A3 row 5, checked offscreen): A WINDOW RESIZED ON EVERY FRAME, AND MOVED TO ANOTHER SCALE. Zoomed
    /// with the grid open, 24 frames, each at a new size (wider, narrower, taller, a fractional logical size), with a
    /// change from 150 % to 125 % and on to 175 % in the middle, each frame rendered at the window's own size (as the
    /// renderer reconfigures its surface to the window before drawing): on every frame the edge's three bands are drawn
    /// where the window has its bars transparent (no transparent bar without its band), and nothing fails (so nothing
    /// counts towards the limit that switches the edge off for the session).
    fn resize(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        let r = rig(gpu, 1.5, (1800, 1200));
        edge.attach(&r.ui);
        let s = states().into_iter().find(|s| s.name == "zoom-grid").expect("zoom-grid");
        let _ = r.draw_with(gpu, &s, Some((edge, true)));
        let mut scale = 1.5f32;
        let (mut bad, mut frames) = (0, 0);
        for k in 0..24u32 {
            if k == 8 {
                scale = 1.25;
                r.adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
                r.ui.global::<Theme>().set_device_scale(scale);
            }
            if k == 16 {
                scale = 1.75;
                r.adapter.window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
                r.ui.global::<Theme>().set_device_scale(scale);
            }
            let phys = (1500 + (k * 37) % 400 + k % 3, 1000 + (k * 53) % 300 + (k % 2));
            r.adapter.size.set(slint::PhysicalSize::new(phys.0, phys.1));
            r.adapter.window.dispatch_event(WindowEvent::Resized { size: slint::LogicalSize::new(phys.0 as f32 / scale, phys.1 as f32 / scale) });
            let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("resize-frame"),
                size: wgpu::Extent3d { width: phys.0, height: phys.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
            slint::platform::update_timers_and_animations();
            edge.before(&r.ui, true);
            r.adapter.renderer.render_to_texture(&target).expect("render");
            edge.after();
            frames += 1;
            let ef = edge.edge.borrow().frame.clone();
            let under = r.ui.get_stage_under();
            let l = edge.edge.borrow().layout();
            let want = l.map(|l| soft_edge_wire::BANDS.map(|b| l.rect(b).is_some())).unwrap_or_default();
            let ok = ef.failed.is_empty() && under && ef.drawn == want && want[0] && want[1];
            if !ok {
                bad += 1;
                failures.push(format!(
                    "resize frame {k} ({}x{} at {scale}): the edge {under}, bands drawn {:?} of {want:?}, failed {:?}",
                    phys.0, phys.1, ef.drawn, ef.failed
                ));
            }
        }
        println!("EDGE-RESIZE: {frames} frames, each at a new size, 150 -> 125 -> 175 %: {bad} with a transparent bar without its band or a failure");
        r.ui.hide().ok();
        failures
    }

    /// A3e (RULINGS-A3 row 4): NO DEVICE POLL AT REST. Zoomed with the grid open and the tones settled, 600 frames in
    /// which nothing under the bands changes (each followed by the tick's `collect`, with no other poll in this
    /// harness, so every poll counted is the edge's own): no mean is read back and the edge polls the device 0 times.
    /// Then a change of photo: the means are read back while the tones ease, and at most once per frame read; the tones
    /// settle. In the app the GPU timestamps' read-back, opened on the same frames, makes those polls instead.
    /// FALSIFIER (run): read the means back on every frame (`wants_read` returning true): 600 reads and polls at rest.
    fn polls(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        let r = rig(gpu, 1.5, (1800, 1200));
        edge.attach(&r.ui);
        let s = states().into_iter().find(|s| s.name == "zoom-grid").expect("zoom-grid");
        let _ = r.draw_with(gpu, &s, Some((edge, true)));
        let frame = || {
            CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
            slint::platform::update_timers_and_animations();
            edge.before(&r.ui, true);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            edge.after();
            let _ = edge.edge.borrow_mut().collect(false);
        };
        let counts = || {
            let e = edge.edge.borrow();
            (e.reads, e.polls)
        };
        // Settle: the tones eased and every read-back in (ten quiet frames in a row).
        let (t0, mut quiet) = (std::time::Instant::now(), 0);
        while quiet < 10 && t0.elapsed() < Duration::from_secs(5) {
            let before = counts();
            frame();
            quiet = if !edge.edge.borrow().easing() && counts() == before { quiet + 1 } else { 0 };
            std::thread::sleep(Duration::from_millis(5));
        }
        let (r0, p0) = counts();
        for _ in 0..600 {
            frame();
        }
        let (r1, p1) = counts();
        println!("EDGE-POLLS at rest, 600 frames: {} means read back, {} device polls by the edge", r1 - r0, p1 - p0);
        if r1 != r0 || p1 != p0 {
            failures.push(format!("polls: at rest 600 frames read the means back {} times and polled {} times", r1 - r0, p1 - p0));
        }
        // A change of photo to one of another colour: read back while the tones ease.
        let mut blue = SharedPixelBuffer::<Rgba8Pixel>::new(1500, 1000);
        blue.make_mut_slice().fill(Rgba8Pixel { r: 20, g: 60, b: 160, a: 255 });
        // The photo and its zoomed region tile (the tile covers the window while zoomed).
        r.ui.set_photo(Image::from_rgba8(blue.clone()));
        r.ui.set_region_photo(Image::from_rgba8(blue));
        let (mut frames, t0) = (0u32, std::time::Instant::now());
        loop {
            frame();
            frames += 1;
            std::thread::sleep(Duration::from_millis(4));
            if frames > 3 && !edge.edge.borrow().easing() || t0.elapsed() > Duration::from_secs(5) {
                break;
            }
        }
        let (r2, p2) = counts();
        println!(
            "EDGE-POLLS while the tones ease after a change of photo: {frames} frames ({:.0} ms), {} means read back, {} device polls by the edge ({:.0} per 600 frames)",
            t0.elapsed().as_secs_f64() * 1e3,
            r2 - r1,
            p2 - p1,
            f64::from((p2 - p1) as u32) * 600.0 / f64::from(frames)
        );
        if edge.edge.borrow().easing() {
            failures.push("polls: the tones did not settle after a change of photo".into());
        }
        if r2 == r1 || p2 - p1 > r2 - r1 {
            failures.push(format!("polls: after a change of photo {} reads and {} polls", r2 - r1, p2 - p1));
        }
        r.ui.set_photo(picture(1500, 1000, 1));
        r.ui.set_region_photo(picture(900, 700, 2));
        r.ui.hide().ok();
        failures
    }

    /// A3e (RULINGS-A3 row 1): ENTERING AND LEAVING FULLSCREEN, THE BANDS FADE WITH THEIR BARS. Zoomed, the filmstrip
    /// shown, "Interface motion" on: every frame of the fade into fullscreen and out again, 20 ms apart (the window's
    /// own clock), with the edge on exactly when `Glass::edge_condition` has it on (the bars on screen: `chrome-shown`).
    /// While the chrome is fading the edge state holds (the stage under the bars, the bars transparent), both band
    /// images are drawn with the chrome's opacity (`chrome-eff`), and no frame shows the solid bar over the photo;
    /// once the fade is over, fullscreen has no edge and no band. With "Interface motion" off the switch is instant
    /// both ways (no edge on the first fullscreen frame; both bands at full strength on the first frame out).
    /// FALSIFIER (run): give `stage-under` back its `!root.immersive` (the edge ends on the first fullscreen frame
    /// and starts at full strength on the first frame out); or drop the bands' `opacity: root.chrome-eff`.
    fn fade(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        let (scale, phys) = (1.5f32, (1800u32, 1200u32));
        let r = rig(gpu, scale, phys);
        edge.attach(&r.ui);
        let s = states().into_iter().find(|s| s.name == "zoom").expect("zoom");
        let _ = r.draw_with(gpu, &s, Some((edge, true)));
        let theme = r.ui.global::<Theme>();
        let base = theme.get_base();
        let bar_rows = (44.0 * scale) as u32;
        // One frame `dt` after the last: the edge on as the app's condition has it, then the frame.
        #[expect(clippy::type_complexity, reason = "the type is written out where it is used; a named alias would only move it")]
        let frame = |dt: Duration| -> (Vec<u8>, f32, bool, Vec<([i32; 4], f32)>, [bool; 3]) {
            CLOCK.with(|c| c.set(c.get() + dt));
            slint::platform::update_timers_and_animations();
            let on = r.ui.get_chrome_shown() && !r.ui.get_mac_experiment_host();
            edge.before(&r.ui, on);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            edge.after();
            let px = read_rgba(gpu, &r.target);
            (px, r.ui.get_toolbar_state().chrome_eff, r.ui.get_stage_under(), edge.alphas.borrow().clone(), edge.edge.borrow().frame.drawn)
        };
        // The share of the title bar's pixels that are exactly the solid bar's colour.
        let solid_share = |px: &[u8]| -> f64 {
            let n = (bar_rows * phys.0) as usize;
            let same = (0..n).filter(|&i| px[i * 4] == base.red() && px[i * 4 + 1] == base.green() && px[i * 4 + 2] == base.blue()).count();
            same as f64 / n as f64
        };
        for (dir, immersive) in [("into fullscreen", true), ("out of fullscreen", false)] {
            r.ui.set_immersive(immersive);
            let mut faded = 0;
            for k in 0..20 {
                let (px, eff, under, alphas, drawn) = frame(Duration::from_millis(20));
                let fading = eff > 0.001;
                let share = solid_share(&px);
                println!(
                    "EDGE-FADE {dir} frame {k}: chrome {eff:.3}, edge {under}, bands drawn {:?} at {:?}, solid bar on {:.1} % of the bar",
                    &drawn[..2],
                    alphas.iter().map(|a| (a.1 * 1000.0).round() / 1000.0).collect::<Vec<_>>(),
                    100.0 * share
                );
                if fading || !immersive {
                    faded += usize::from(fading && eff < 0.999);
                    if !under {
                        failures.push(format!("fade {dir} frame {k}: the chrome at {eff:.3} but the edge is off (solid bars)"));
                    }
                    if eff > 0.01 && (!drawn[0] || !drawn[1] || alphas.len() != 2) {
                        failures.push(format!("fade {dir} frame {k}: the chrome at {eff:.3} but the bands drawn {:?}", &drawn[..2]));
                    }
                    if let Some(a) = alphas.iter().find(|a| (a.1 - eff).abs() > 0.002) {
                        failures.push(format!("fade {dir} frame {k}: a band at opacity {:.3} under chrome at {eff:.3}", a.1));
                    }
                    if eff > 0.01 && share > 0.5 {
                        failures.push(format!("fade {dir} frame {k}: the solid bar shows on {:.1} % of the bar", 100.0 * share));
                    }
                } else if under || drawn[0] || drawn[1] {
                    failures.push(format!("fade {dir} frame {k}: fullscreen after the fade still has the edge ({under}, {:?})", &drawn[..2]));
                }
            }
            if faded < 3 {
                failures.push(format!("fade {dir}: only {faded} frames inside the fade (the fade did not run)"));
            }
        }
        // "Interface motion" off: instant both ways.
        r.ui.set_motion_ui(false);
        r.ui.set_immersive(true);
        let (_, eff, under, _, drawn) = frame(Duration::from_millis(20));
        println!("EDGE-FADE motion off, into fullscreen: chrome {eff:.3}, edge {under}, bands {:?}", &drawn[..2]);
        if under || drawn[0] || drawn[1] || eff != 0.0 {
            failures.push(format!("motion off: the first fullscreen frame has chrome {eff} and the edge {under}, bands {:?}", &drawn[..2]));
        }
        r.ui.set_immersive(false);
        let (_, eff, under, alphas, drawn) = frame(Duration::from_millis(20));
        println!("EDGE-FADE motion off, out of fullscreen: chrome {eff:.3}, edge {under}, bands {:?} at {alphas:?}", &drawn[..2]);
        if !under || !drawn[0] || !drawn[1] || alphas.iter().any(|a| a.1 != 1.0) {
            failures.push(format!("motion off: the first frame out has the edge {under}, bands {:?} at {alphas:?}", &drawn[..2]));
        }
        r.ui.set_motion_ui(true);
        r.ui.hide().ok();
        failures
    }

    /// A3e (RULINGS-A3 row 3): THE SIDE BAND HOLDS ONLY WHAT ITS CURRENT PICTURE IS DRAWN FROM, and nothing once it is
    /// not drawn. The photo is a GPU texture here (as the app's decoded photos are), the region tile a CPU picture:
    /// zoomed with the grid open the edge holds one view (the photo) and one upload (the tile); after a change of photo
    /// still one of each (the new one); with the grid closed no upload, no key, neither of its textures (after
    /// `KEEP_WORK`), none of its pass's work textures, and the window's side image empty, the photo's one view kept for
    /// the bars' tone; in fullscreen and with the edge off, nothing.
    /// FALSIFIER (run): drop `self.release_side()` from `EdgeGpu::begin`: the grid closed still holds the tile's upload and
    /// the textures; or drop the two `retain`s in `draw_side`: after the change of photo the first photo's view is still
    /// held.
    fn held(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        let r = rig(gpu, 1.5, (1800, 1200));
        edge.attach(&r.ui);
        let texture_photo = |seed: u32| -> Image {
            let (w, h) = (1500u32, 1000u32);
            let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("held-photo"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                // What Slint takes as an image (as the app's decoded photos are made).
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let px = picture(w, h, seed).to_rgba8().expect("pixels");
            gpu.queue.write_texture(
                tex.as_image_copy(),
                px.as_bytes(),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            Image::try_from(tex).expect("a GPU photo")
        };
        let st = |n: &str| states().into_iter().find(|s| s.name == n).expect("state");
        let held = |what: &str, failures: &mut Vec<String>, want: (usize, usize, bool, usize, bool)| {
            let h = edge.edge.borrow().side_held();
            let side_img = r.ui.get_edge_side_canvas().size();
            println!("EDGE-HELD {what}: {h:?}; the window's side image {}x{}", side_img.width, side_img.height);
            let got = (h.views, h.pics, h.key, h.textures, h.work_bytes > 0);
            if got != want {
                failures.push(format!("held: {what}: views, uploads, key, textures, work {got:?}, want {want:?}"));
            }
            if !want.4 && side_img.width > 0 {
                failures.push(format!("held: {what}: the window still shows a side image"));
            }
        };
        r.ui.set_photo(texture_photo(11));
        let _ = r.draw_with(gpu, &st("zoom-grid"), Some((edge, true)));
        held("zoomed, the grid open", &mut failures, (1, 1, true, 2, true));
        r.ui.set_photo(texture_photo(12));
        let _ = r.draw_with(gpu, &st("zoom-grid"), Some((edge, true)));
        held("after a change of photo", &mut failures, (1, 1, true, 2, true));
        let _ = r.draw_with(gpu, &st("zoom"), Some((edge, true)));
        // The review's fix 5: the grid closed, its left show handle can bring the edge back, so the band's own textures
        // are kept for `KEEP_WORK`; the photo's upload and the key go at once. One view stays: the photo's own, which the
        // title bar's and the filmstrip's tone reads (B4: `EdgeGpu::tone_frame` reads the shown photo's nearest strips
        // through it whenever they change, and `keep_used_pictures` keeps it while `near_key` holds that photo's result;
        // it goes with the photo).
        held("the grid closed (kept for the show handle)", &mut failures, (1, 0, false, 2, true));
        std::thread::sleep(soft_edge_wire::KEEP_WORK + Duration::from_millis(100));
        let _ = r.draw_with(gpu, &st("zoom"), Some((edge, true)));
        held("the grid closed, after the wait", &mut failures, (1, 0, false, 0, false));
        let _ = r.draw_with(gpu, &st("zoom-grid"), Some((edge, true)));
        let _ = r.draw_with(gpu, &st("fullscreen-zoom"), Some((edge, false)));
        held("fullscreen", &mut failures, (0, 0, false, 0, false));
        let _ = r.draw_with(gpu, &st("zoom-grid"), Some((edge, true)));
        let _ = r.draw_with(gpu, &st("zoom-grid"), Some((edge, false)));
        held("the edge off", &mut failures, (0, 0, false, 0, false));
        r.ui.set_photo(picture(1500, 1000, 1));
        r.ui.hide().ok();
        failures
    }


    // ── A3d (PLAN-A3 section 10): the handles, the hairline and the scroll sliders, drawn offscreen ──────────────

    /// A3d: the pointer moved to (x, y), window logical px.
    fn pointer(r: &Rig, x: f32, y: f32) {
        r.adapter.window.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
    }

    /// A3d: the left button pressed (`down`) or released at (x, y).
    fn button(r: &Rig, x: f32, y: f32, down: bool) {
        let position = slint::LogicalPosition::new(x, y);
        let button = slint::platform::PointerEventButton::Left;
        r.adapter.window.dispatch_event(if down { WindowEvent::PointerPressed { position, button } } else { WindowEvent::PointerReleased { position, button } });
    }

    /// A3d: three frames with the edge as `on`, the clock a minute on each time (every reveal and colour change has
    /// ended), without writing the window's state again; the last frame's pixels.
    fn settle(gpu: &Gpu, r: &Rig, edge: &EdgeRun, on: bool) -> Vec<u8> {
        let mut px = Vec::new();
        for _ in 0..3 {
            CLOCK.with(|c| c.set(c.get() + Duration::from_secs(60)));
            slint::platform::update_timers_and_animations();
            edge.before(&r.ui, on);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            edge.after();
            px = read_rgba(gpu, &r.target);
        }
        px
    }

    fn rgba(c: slint::Color) -> [u8; 4] {
        [c.red(), c.green(), c.blue(), c.alpha()]
    }

    /// A3d: the largest difference (of 255) between `on` and the colours `layers` (straight RGBA, bottom first) laid over
    /// `ground` (the same frame without them), over the device rectangle `[x0, x1) x [y0, y1)` less `skip`; and the
    /// pixel count.
    fn over(on: &[u8], ground: &[u8], w: u32, rect: (u32, u32, u32, u32), layers: &[[u8; 4]], skip: &dyn Fn(u32, u32) -> bool) -> (f64, usize) {
        let (mut mx, mut n) = (0.0f64, 0usize);
        for y in rect.1..rect.3 {
            for x in rect.0..rect.2 {
                if skip(x, y) {
                    continue;
                }
                let i = ((y * w + x) * 4) as usize;
                for k in 0..3 {
                    let mut v = f64::from(ground[i + k]);
                    for c in layers {
                        let a = f64::from(c[3]) / 255.0;
                        v = v * (1.0 - a) + f64::from(c[k]) * a;
                    }
                    mx = mx.max((f64::from(on[i + k]) - v).abs());
                }
                n += 1;
            }
        }
        (mx, n)
    }

    /// A3d: the device bounding box of the pixels where `a` and `b` differ (x0, y0, x1, y1, end exclusive).
    fn bbox(a: &[u8], b: &[u8], w: u32) -> Option<(u32, u32, u32, u32)> {
        let mut bb: Option<(u32, u32, u32, u32)> = None;
        for p in 0..a.len() / 4 {
            if a[p * 4..p * 4 + 3] != b[p * 4..p * 4 + 3] {
                let (x, y) = (p as u32 % w, p as u32 / w);
                bb = Some(bb.map_or((x, y, x + 1, y + 1), |q| (q.0.min(x), q.1.min(y), q.2.max(x + 1), q.3.max(y + 1))));
            }
        }
        bb
    }

    /// A3d: the theme's colours a check makes transparent for its ground frame, and puts back.
    fn clear_tokens(th: &Theme, names: &[&str]) -> Vec<(String, slint::Color)> {
        let t = slint::Color::from_argb_u8(0, 0, 0, 0);
        names
            .iter()
            .map(|n| {
                let old = match *n {
                    "dark-glass" => { let o = th.get_dark_glass(); th.set_dark_glass(t); o }
                    "dark-glass-rim" => { let o = th.get_dark_glass_rim(); th.set_dark_glass_rim(t); o }
                    "icon-glass" => { let o = th.get_icon_glass(); th.set_icon_glass(t); o }
                    "hover" => { let o = th.get_hover(); th.set_hover(t); o }
                    "edge-thumb" => { let o = th.get_edge_thumb(); th.set_edge_thumb(t); o }
                    "edge-thumb-hot" => { let o = th.get_edge_thumb_hot(); th.set_edge_thumb_hot(t); o }
                    "edge-track" => { let o = th.get_edge_track(); th.set_edge_track(t); o }
                    "bar-rim" => { let o = th.get_bar_rim(); th.set_bar_rim(t); o } // A7 (S3)
                    other => panic!("no token {other}"),
                };
                (n.to_string(), old)
            })
            .collect()
    }

    fn put_tokens(th: &Theme, saved: Vec<(String, slint::Color)>) {
        for (n, c) in saved {
            match n.as_str() {
                "dark-glass" => th.set_dark_glass(c),
                "dark-glass-rim" => th.set_dark_glass_rim(c),
                "icon-glass" => th.set_icon_glass(c),
                "hover" => th.set_hover(c),
                "edge-thumb" => th.set_edge_thumb(c),
                "edge-thumb-hot" => th.set_edge_thumb_hot(c),
                "edge-track" => th.set_edge_track(c),
                "bar-rim" => th.set_bar_rim(c), // A7 (S3)
                _ => unreachable!(),
            }
        }
    }

    /// A3d: A SHOW HANDLE OVER ITS EDGE, measured. The handle's body (found as the pixels that change when its colours
    /// are made transparent) is an even number of real pixels (`Theme.even-px`); inside its rim and away from its rounded
    /// corners and its icon every pixel is dark glass 55 (`Theme.dark-glass`) over what lies beneath, within 1 of 255; the
    /// rim's middle is the white 10 % hairline (`Theme.dark-glass-rim`) over the glass; under the pointer the body is the
    /// hover wash (`Theme.hover`) over the same glass (see-through). Returns the failures and a report line.
    fn handle_check(gpu: &Gpu, r: &Rig, edge: &EdgeRun, key: &str, scale: f32, design: (f32, f32), at_rest: (f32, f32), failures: &mut Vec<String>) {
        let th = r.ui.global::<Theme>();
        let w = r.target.width();
        pointer(r, at_rest.0, at_rest.1);
        let on = settle(gpu, r, edge, true);
        let saved = clear_tokens(&th, &["dark-glass", "dark-glass-rim", "icon-glass"]);
        let mut ground = settle(gpu, r, edge, true);
        let (glass, rim) = (rgba(saved[0].1), rgba(saved[1].1));
        put_tokens(&th, saved);
        // A7 (item 2): the title bar's icons are `icon-glass` too with the edge on, so the bar's rows are taken out of the
        // search for the handle (they change with that token as well).
        let bar_bytes = ((44.0 * scale).ceil() as usize) * w as usize * 4;
        ground[..bar_bytes.min(on.len())].copy_from_slice(&on[..bar_bytes.min(on.len())]);
        let Some(bb) = bbox(&on, &ground, w) else {
            failures.push(format!("{key}: the handle is not drawn"));
            return;
        };
        let real = |len: f32| ((len * scale / 2.0) - 0.001).ceil() * 2.0;
        if (bb.2 - bb.0, bb.3 - bb.1) != (real(design.0) as u32, real(design.1) as u32) {
            failures.push(format!("{key}: the handle covers {:?} real px, not the even {} x {}", (bb.2 - bb.0, bb.3 - bb.1), real(design.0), real(design.1)));
        }
        let rimw = scale.ceil() as u32;
        let corner = (8.0 * scale).ceil() as u32 + 1;
        let (cx, cy) = ((bb.0 + bb.2) as f32 / 2.0, (bb.1 + bb.3) as f32 / 2.0);
        let icon = 8.0 * scale + 2.0;
        let inner = (bb.0 + rimw + 1, bb.1 + rimw + 1, bb.2 - rimw - 1, bb.3 - rimw - 1);
        let skip = |x: u32, y: u32| {
            let near_corner = (x < bb.0 + corner || x >= bb.2 - corner) && (y < bb.1 + corner || y >= bb.3 - corner);
            near_corner || ((x as f32 + 0.5 - cx).abs() < icon && (y as f32 + 0.5 - cy).abs() < icon)
        };
        let (body, n) = over(&on, &ground, w, inner, &[glass], &skip);
        // the rim: the top row's middle third, as the hairline over the glass, or over the ground alone (reported)
        let third = (bb.2 - bb.0) / 3;
        let top = (bb.0 + third, bb.1, bb.2 - third, bb.1 + 1);
        let none = |_: u32, _: u32| false;
        let (rim_glass, _) = over(&on, &ground, w, top, &[glass, rim], &none);
        let (rim_alone, _) = over(&on, &ground, w, top, &[rim], &none);
        // under the pointer
        pointer(r, cx / scale, cy / scale);
        let hov = settle(gpu, r, edge, true);
        let saved = clear_tokens(&th, &["dark-glass", "dark-glass-rim", "icon-glass", "hover"]);
        let hground = settle(gpu, r, edge, true);
        let wash = rgba(saved[3].1);
        put_tokens(&th, saved);
        let (hbody, _) = over(&hov, &hground, w, inner, &[glass, wash], &skip);
        println!(
            "EDGE-A3D {key} handle: {} x {} real px at ({}, {}); body {n} px, dark glass over the edge within {body:.2}; rim's middle as the hairline over the glass {rim_glass:.2} (over the ground alone {rim_alone:.2}); under the pointer the wash over the glass within {hbody:.2}",
            bb.2 - bb.0, bb.3 - bb.1, bb.0, bb.1
        );
        if n == 0 || body > 1.0 {
            failures.push(format!("{key}: the handle's body is {body:.2} of 255 from dark glass over the edge ({n} px)"));
        }
        if rim_glass > 1.0 {
            failures.push(format!("{key}: the handle's rim is {rim_glass:.2} of 255 from the hairline over the glass"));
        }
        if hbody > 1.0 {
            failures.push(format!("{key}: under the pointer the handle's body is {hbody:.2} of 255 from the wash over the glass"));
        }
        pointer(r, at_rest.0, at_rest.1);
    }

    /// A3d: A SLIDER'S THUMB AND TRACK, measured in one state: the thumb's inside (away from its rounded ends) is
    /// `thumb` over what lies beneath (or exactly the accent while pressed), and where `track` is given, the track's inside
    /// past the thumb is `track` over what lies beneath, each within 1 of 255; where the shown track runs under the
    /// see-through thumb (on its axis), the thumb lies over the track there. `thumb_r`, the track's part past the thumb
    /// and the track's whole band: logical rectangles.
    fn slider_check(
        gpu: &Gpu,
        r: &Rig,
        edge: &EdgeRun,
        what: &str,
        scale: f32,
        thumb_r: [f32; 4],
        thumb: (&str, bool),
        track: Option<([f32; 4], [f32; 4], &str)>,
        failures: &mut Vec<String>,
    ) -> String {
        let th = r.ui.global::<Theme>();
        let w = r.target.width();
        let on = settle(gpu, r, edge, true);
        let mut names = vec![];
        if !thumb.1 {
            names.push(thumb.0);
        }
        if let Some((_, _, t)) = track {
            names.push(t);
            // A7 (S3): the thumb's thin dark edge lies between the track and the thumb, so with the track measured it
            // is taken out too and put back in its place in the layers below.
            names.push("bar-rim");
        }
        let saved = clear_tokens(&th, &names);
        let ground = settle(gpu, r, edge, true);
        let colour_of = |n: &str| saved.iter().find(|s| s.0 == n).map(|s| rgba(s.1));
        let (thumb_c, track_c, rim_c) = (colour_of(thumb.0), track.and_then(|t| colour_of(t.2)), colour_of("bar-rim"));
        put_tokens(&th, saved);
        let along_x = thumb_r[2] > thumb_r[3];
        // the inside: one real pixel in from the long sides, the rounded ends left out
        let inside = |l: [f32; 4]| {
            let (x0, y0, x1, y1) = (l[0] * scale, l[1] * scale, (l[0] + l[2]) * scale, (l[1] + l[3]) * scale);
            let end = l[2].min(l[3]) / 2.0 * scale;
            if along_x {
                ((x0 + end).ceil() as u32 + 1, y0.ceil() as u32 + 1, (x1 - end).floor() as u32 - 1, y1.floor() as u32 - 1)
            } else {
                (x0.ceil() as u32 + 1, (y0 + end).ceil() as u32 + 1, x1.floor() as u32 - 1, (y1 - end).floor() as u32 - 1)
            }
        };
        let none = |_: u32, _: u32| false;
        let ti = inside(thumb_r);
        let (td, tn) = if thumb.1 {
            let a = rgba(th.get_accent());
            over(&on, &ground, w, ti, &[[a[0], a[1], a[2], 255]], &none)
        } else if let Some((_, band, _)) = track {
            // the track's band in device px; a pixel its long edge only partly covers (at 125 % and 175 % the bars'
            // tracks lie on half pixels: the dock's pad and the strip's top, as before this step) is left out
            let (b0, b1) = if along_x { (band[1] * scale, (band[1] + band[3]) * scale) } else { (band[0] * scale, (band[0] + band[2]) * scale) };
            let cover = move |x: u32, y: u32| {
                let v = if along_x { y as f32 } else { x as f32 };
                ((v + 1.0).min(b1) - v.max(b0)).clamp(0.0, 1.0)
            };
            let not_off = move |x: u32, y: u32| cover(x, y) > 0.001;
            let not_on = move |x: u32, y: u32| cover(x, y) < 0.999;
            let (tc, kc, rc) = (thumb_c.expect("the thumb"), track_c.expect("the track"), rim_c.expect("the edge"));
            let (d1, n1) = over(&on, &ground, w, ti, &[rc, tc], &not_off);
            let (d2, n2) = over(&on, &ground, w, ti, &[kc, rc, tc], &not_on);
            (d1.max(d2), n1 + n2)
        } else {
            over(&on, &ground, w, ti, &[thumb_c.expect("the thumb")], &none)
        };
        let mut line = format!("{what}: thumb {} within {td:.2} over {tn} px", if thumb.1 { "the accent" } else { thumb.0 });
        if td > 1.0 || tn == 0 {
            failures.push(format!("{what}: the thumb is {td:.2} of 255 from {} ({tn} px)", thumb.0));
        }
        if let Some((tr, _, name)) = track {
            let c = track_c.expect("the track's colour");
            // A7 (S3): beside the thumb nothing but the track lies over the ground (the edge is under the thumb only).
            let (kd, kn) = over(&on, &ground, w, inside(tr), &[c], &none);
            line += &format!("; track {name} within {kd:.2} over {kn} px");
            if kd > 1.0 || kn == 0 {
                failures.push(format!("{what}: the track is {kd:.2} of 255 from {name} ({kn} px)"));
            }
        }
        line
    }

    /// A3d (PLAN-A3 section 10; the finish line of `BRIEF-A3d-handles.md`): THE STATES THIS STEP DRAWS, with the soft edge
    /// on, at 100, 125, 150, 175 and 200 % (1200 x 800 logical), each against section 10's numbers:
    /// - the bottom show handle up (the filmstrip hidden): the bottom slot holds the show handle's edge (170 deep, blur
    ///   13 u^3, shade 0.50 u^3), drawn at full strength once revealed, against the CPU reference of section 2 (as A3c's
    ///   bands); the handle is dark glass 55 with its hairline, and the hover wash over it;
    /// - the left show handle up (the grid closed): the side slot holds the same edge from the left, against the reference
    ///   and with the seam check where it ends; the handle likewise;
    /// - the hairline with the pointer in the grab zone: exactly `Theme.line-px(1px)` real columns from where the side
    ///   band ends, from the title bar's bottom to the filmstrip's top, white 35 % over the edge within 1 of 255, the
    ///   columns on either side untouched (whole pixels, no anti-aliased edge); nothing at rest; the accent while pressed;
    /// - the grid's scroll bar and the filmstrip's seek bar at rest (thumb white 35 %), with the pointer on the bar (thumb
    ///   white 55 %, track white 12 %) and pressed (thumb the accent, track white 12 %);
    /// - and at 150 %, 600 frames at rest with a show handle's edge up: no read-back and no device poll.
    ///   (The show edge's numbers themselves are pinned by the rig row `a_show_handle_brings_its_soft_edge_not_the_gradient`;
    ///   the reference here checks the pass against the band the layout gives, as A3c's references do.)
    ///   FALSIFIERS (run): draw the hairline `width: 1px` (not `Theme.line-px(1px)`): at 150 % it covers one of the two
    ///   real columns (88 of 255 off, the accent 253 off); pass the grid's bar today's colours (`thumb-rest: Theme.block`
    ///   with the edge on): the slider checks fail.
    pub fn handles(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
            let (w, h) = phys;
            let (lw, lh) = (w as f32 / scale, h as f32 / scale);
            let r = rig(gpu, scale, phys);
            edge.attach(&r.ui);
            let at = format!("{}x{}@{}", w, h, scale);
            let rows170 = soft_edge_wire::rows_for(soft_edge_wire::SHOW_LEN, scale);
            // 1. The bottom show handle and its edge.
            let s = State { name: "show-bottom", zoom: 3.3, pan: (37.25, -21.5), region: true, film: false, ..BASE };
            let _ = r.draw_with(gpu, &s, Some((edge, true)));
            pointer(&r, lw / 2.0, lh - 6.0);
            edge.edge.borrow_mut().capture = true;
            let on = settle(gpu, &r, edge, true);
            edge.edge.borrow_mut().capture = false;
            let ef = edge.edge.borrow().frame.clone();
            let l = edge.edge.borrow().layout().expect("a layout");
            let key = format!("{at}-show-bottom");
            if !l.is_show(Band::Bottom) || l.rect(Band::Bottom) != Some([0, h - rows170, w, rows170]) || !ef.drawn[1] || !ef.failed.is_empty() {
                failures.push(format!("{key}: the bottom slot is {:?} (show {}), drawn {:?}, failed {:?}", l.rect(Band::Bottom), l.is_show(Band::Bottom), ef.drawn, ef.failed));
            }
            // The review's fix 1: the show edge is drawn in the stage from its own canvas (no marker any more), so its
            // full strength is read from the frame: its pixels are the canvas's 1:1 wherever nothing lies over it.
            // The stage's controls lie over the band: the left pill and the info panel (the window's defaults), and the
            // handle with the pills in the bottom 56 px; those pixels are left out.
            let (ox, oy) = (r.ui.get_stage_x(), r.ui.get_content_top());
            // Each control with its shadow (17 November 2026: a shadow falls off over its whole reach, 1.5 times the
            // panels' 12 px blur round the shape and 4 px down), plus 2 screen px.
            let (side, up, down) = (18.0 * scale + 2.0, 14.0 * scale + 2.0, 22.0 * scale + 2.0);
            let controls: Vec<[f32; 4]> = [stage_rect(&r.ui, glass_registry::SceneHost::LeftPill.index()), stage_rect(&r.ui, glass_registry::GlassId::Info.index())]
                .iter()
                .map(|g| [(ox + g.x) * scale - side, (oy + g.y) * scale - up, (ox + g.x + g.w) * scale + side, (oy + g.y + g.h) * scale + down])
                .collect();
            let low = (lh - 56.0) * scale;
            let skip = |x: u32, y: u32| {
                let (x, y) = (x as f32, y as f32);
                y >= low || controls.iter().any(|o| x >= o[0] && x < o[2] && y >= o[1] && y < o[3])
            };
            let shown = shown_1to1(gpu, edge, &l, &on, phys, &skip);
            if shown < 0.97 {
                failures.push(format!("{key}: the show edge's image is shown 1:1 on {:.1} % of its pixels with its handle revealed", 100.0 * shown));
            }
            let refs = band_references(gpu, edge, &l, &on, &on, phys, &key, &mut failures);
            println!("EDGE-A3D {key}: bottom slot {:?} shown 1:1 on {:.1} %; {} bands referenced", l.rect(Band::Bottom), 100.0 * shown, refs.len());
            handle_check(gpu, &r, edge, &format!("{at}-show-bottom"), scale, (86.0, 28.0), (lw / 2.0, lh - 6.0), &mut failures);
            if scale == 1.5 {
                failures.extend(rest_polls(gpu, &r, edge, &key));
            }
            // 2. The left show handle and its edge.
            let s = State { name: "show-side", zoom: 3.3, pan: (37.25, -21.5), region: true, ..BASE };
            let _ = r.draw_with(gpu, &s, Some((edge, true)));
            pointer(&r, 8.0, lh / 2.0);
            let off = settle(gpu, &r, edge, false);
            edge.edge.borrow_mut().capture = true;
            let on = settle(gpu, &r, edge, true);
            edge.edge.borrow_mut().capture = false;
            let ef = edge.edge.borrow().frame.clone();
            let l = edge.edge.borrow().layout().expect("a layout");
            let key = format!("{at}-show-side");
            if !l.is_show(Band::Side) || l.rect(Band::Side) != Some([0, 0, rows170, h]) || !ef.drawn[2] || !ef.failed.is_empty() {
                failures.push(format!("{key}: the side slot is {:?} (show {}), drawn {:?}, failed {:?}", l.rect(Band::Side), l.is_show(Band::Side), ef.drawn, ef.failed));
            }
            let refs = band_references(gpu, edge, &l, &on, &off, phys, &key, &mut failures);
            println!("EDGE-A3D {key}: side slot {:?}; {} bands referenced", l.rect(Band::Side), refs.len());
            handle_check(gpu, &r, edge, &format!("{at}-show-side"), scale, (30.0, 84.0), (8.0, lh / 2.0), &mut failures);
            // 3. The hairline, near and pressed.
            let s = states().into_iter().find(|s| s.name == "zoom-grid").expect("zoom-grid");
            let _ = r.draw_with(gpu, &s, Some((edge, true)));
            let l = edge.edge.borrow().layout().expect("a layout");
            let key = format!("{at}-hairline");
            let c = l.rect(Band::Side).expect("the grid's side band")[2];
            let lwd = (scale.round() as u32).max(1);
            let (x_line, y_mid) = ((c as f32 + lwd as f32 / 2.0) / scale, lh / 2.0);
            let (y0, y1) = ((44.0 * scale).ceil() as u32, ((lh - 102.0) * scale).floor() as u32);
            pointer(&r, lw * 0.75, y_mid);
            let rest = settle(gpu, &r, edge, true);
            pointer(&r, x_line, y_mid);
            let near = settle(gpu, &r, edge, true);
            let saved = clear_tokens(&r.ui.global::<Theme>(), &["edge-thumb"]);
            let ground = settle(gpu, &r, edge, true);
            let white = rgba(saved[0].1);
            put_tokens(&r.ui.global::<Theme>(), saved);
            let none = |_: u32, _: u32| false;
            let (d, n) = over(&near, &ground, w, (c, y0, c + lwd, y1), &[white], &none);
            let (left, _) = over(&near, &ground, w, (c - 1, y0, c, y1), &[], &none);
            let (right, _) = over(&near, &ground, w, (c + lwd, y0, c + lwd + 1, y1), &[], &none);
            let (rest_d, _) = over(&rest, &ground, w, (c, y0, c + lwd, y1), &[], &none);
            button(&r, x_line, y_mid, true);
            let held = settle(gpu, &r, edge, true);
            let a = rgba(r.ui.global::<Theme>().get_accent());
            let (hd, _) = over(&held, &ground, w, (c, y0, c + lwd, y1), &[[a[0], a[1], a[2], 255]], &none);
            button(&r, x_line, y_mid, false);
            pointer(&r, lw * 0.75, y_mid);
            println!(
                "EDGE-A3D {key}: columns {c}..{} (rows {y0}..{y1}); near: white 35 % over the edge within {d:.2} over {n} px, the columns beside {left:.2} / {right:.2}; at rest {rest_d:.2} from the ground; pressed: the accent within {hd:.2}",
                c + lwd
            );
            if d > 1.0 || n == 0 || left > 0.0 || right > 0.0 || rest_d > 0.0 || hd > 1.0 {
                failures.push(format!("{key}: near {d:.2} ({n} px), beside {left:.2} / {right:.2}, at rest {rest_d:.2}, pressed {hd:.2}"));
            }
            // 4. The grid's scroll bar: rest, the pointer on the bar, pressed.
            let (dock, vp, content) = (r.ui.get_grid_dock_w(), r.ui.get_grid_vp_h(), r.ui.get_grid_virtual_h());
            let trackh = vp - 16.0;
            let thumbh = (trackh * (vp / content)).max(28.0);
            let thumb_r = [dock - 7.0, 44.0 + 8.0, 6.0, thumbh];
            let track_r = [dock - 6.0, 44.0 + 8.0 + thumbh + 2.0, 4.0, trackh - thumbh - 2.0];
            let band_r = [dock - 6.0, 44.0 + 8.0, 4.0, trackh];
            pointer(&r, lw * 0.75, y_mid);
            let a1 = slider_check(gpu, &r, edge, &format!("{at}-gridbar rest"), scale, thumb_r, ("edge-thumb", false), None, &mut failures);
            pointer(&r, dock - 4.0, 44.0 + 8.0 + thumbh + 40.0);
            let a2 = slider_check(gpu, &r, edge, &format!("{at}-gridbar hot"), scale, thumb_r, ("edge-thumb-hot", false), Some((track_r, band_r, "edge-track")), &mut failures);
            button(&r, dock - 4.0, 44.0 + 8.0 + thumbh / 2.0, true);
            let a3 = slider_check(gpu, &r, edge, &format!("{at}-gridbar pressed"), scale, thumb_r, ("accent", true), Some((track_r, band_r, "edge-track")), &mut failures);
            button(&r, dock - 4.0, 44.0 + 8.0 + thumbh / 2.0, false);
            println!("EDGE-A3D {a1}\nEDGE-A3D {a2}\nEDGE-A3D {a3}");
            // 5. The filmstrip's seek bar: rest, the pointer on the bar, pressed.
            let s = states().into_iter().find(|s| s.name == "zoom").expect("zoom");
            r.ui.set_film_vis_frac(0.25);
            r.ui.set_film_frac(0.5);
            pointer(&r, lw / 2.0, lh / 2.0);
            let _ = r.draw_with(gpu, &s, Some((edge, true)));
            let trackw = lw - 16.0;
            let thumbw = (trackw * 0.25).max(28.0);
            let top = lh - 102.0;
            let thumb_r = [8.0 + (trackw - thumbw) * 0.5, top + 3.0, thumbw, 6.0];
            let track_r = [8.0, top + 4.0, (trackw - thumbw) * 0.5 - 2.0, 4.0];
            let band_r = [8.0, top + 4.0, trackw, 4.0];
            let b1 = slider_check(gpu, &r, edge, &format!("{at}-seekbar rest"), scale, thumb_r, ("edge-thumb", false), None, &mut failures);
            pointer(&r, 30.0, top + 6.0);
            let b2 = slider_check(gpu, &r, edge, &format!("{at}-seekbar hot"), scale, thumb_r, ("edge-thumb-hot", false), Some((track_r, band_r, "edge-track")), &mut failures);
            button(&r, thumb_r[0] + thumbw / 2.0, top + 6.0, true);
            let b3 = slider_check(gpu, &r, edge, &format!("{at}-seekbar pressed"), scale, thumb_r, ("accent", true), Some((track_r, band_r, "edge-track")), &mut failures);
            button(&r, thumb_r[0] + thumbw / 2.0, top + 6.0, false);
            println!("EDGE-A3D {b1}\nEDGE-A3D {b2}\nEDGE-A3D {b3}");
            r.ui.set_film_vis_frac(1.0);
            r.ui.hide().ok();
        }
        failures
    }

    /// A3d: 600 frames at rest with a show handle's edge up (after the tones settle): no mean read back, no device poll.
    fn rest_polls(gpu: &Gpu, r: &Rig, edge: &EdgeRun, key: &str) -> Vec<String> {
        let mut failures = vec![];
        let frame = || {
            CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
            slint::platform::update_timers_and_animations();
            edge.before(&r.ui, true);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            edge.after();
            let _ = edge.edge.borrow_mut().collect(false);
        };
        let counts = || {
            let e = edge.edge.borrow();
            (e.reads, e.polls)
        };
        let (t0, mut quiet) = (std::time::Instant::now(), 0);
        while quiet < 10 && t0.elapsed() < Duration::from_secs(5) {
            let before = counts();
            frame();
            let _ = gpu.device.poll(wgpu::PollType::Poll);
            quiet = if !edge.edge.borrow().easing() && counts() == before { quiet + 1 } else { 0 };
            std::thread::sleep(Duration::from_millis(5));
        }
        let (r0, p0) = counts();
        for _ in 0..600 {
            frame();
        }
        let (r1, p1) = counts();
        println!("EDGE-A3D {key}: at rest with the show edge up, 600 frames: {} means read back, {} device polls by the edge", r1 - r0, p1 - p0);
        if r1 != r0 || p1 != p0 {
            failures.push(format!("{key}: at rest with the show edge up, {} reads and {} polls in 600 frames", r1 - r0, p1 - p0));
        }
        failures
    }

    /// Each band against the definition on the same frame; the side band's picture against Slint's drawing of the
    /// photo; the frame showing each band 1:1.
    /// A7 batch 2 (C2): the shown w at every frame column (cells' centres, linear between), read back.
    fn c2_shown(gpu: &Gpu, e: &soft_edge_wire::EdgeGpu, l: &soft_edge_wire::Layout) -> Vec<f64> {
        let p = falcon_gpu::soft_edge::c2::C2Params { scale: l.scale, frame_w: l.frame.0, k: 1.0 };
        let n = p.cells() as usize;
        let (_, _, raw) = sle::read_tex(&gpu.device, &gpu.queue, e.c2_row().shown_texture());
        let cells: Vec<f64> = raw.chunks_exact(4).take(n).map(|c| f64::from(f32::from_le_bytes([c[0], c[1], c[2], c[3]]))).collect();
        let cp = f64::from(p.cell_px());
        (0..l.frame.0)
            .map(|x| {
                let q = (f64::from(x) + 0.5) / cp - 0.5;
                let c0 = q.floor() as i64;
                let c = |i: i64| cells[i.clamp(0, n as i64 - 1) as usize];
                c(c0) * (1.0 - (q - c0 as f64)) + c(c0 + 1) * (q - c0 as f64)
            })
            .collect()
    }

    fn band_references(gpu: &Gpu, edge: &EdgeRun, l: &soft_edge_wire::Layout, on: &[u8], off: &[u8], phys: (u32, u32), key: &str, failures: &mut Vec<String>) -> Vec<sle::RefDiff> {
        let (w, h) = phys;
        let e = edge.edge.borrow();
        let (cw, _, canvas) = sle::read_tex(&gpu.device, &gpu.queue, e.canvas_texture().expect("canvas"));
        let mut out = vec![];
        for (b, read, buf, row) in &e.captured {
            let src = Pic { rect: *read, stride: read[2], data: sle::map_rows(&gpu.device, buf, *row, read[2], read[3]), bgra: false };
            let band = l.band(*b, e.tones[*b as usize].cur).expect("band");
            let cy = l.clip(*b).expect("clip")[1] as i64;
            let ry = band.rect[1] as i64;
            let at = |fx: i64, fy: i64| -> [f64; 3] {
                let i = (((fy - ry + cy) as u32 * cw + fx as u32) * 4) as usize;
                [canvas[i], canvas[i + 1], canvas[i + 2]].map(|v| f64::from(v) / 255.0)
            };
            // A7 batch 2 (C2): the title bar's band composes a0 + (a1 - a0) w above the bar's bottom (w as shown, read
            // back), a0 below; C2's own rows check w against the script.
            let wv: Vec<f64> = if *b == Band::Top { c2_shown(gpu, &e, l) } else { vec![] };
            let split = i64::from(soft_edge_wire::rows_for(falcon_gpu::soft_edge::c2::BAR, l.scale));
            let sc = f64::from(l.scale);
            let alpha = |fx: i64, fy: i64, a0: f64| -> f64 {
                if fy >= split {
                    return a0;
                }
                let d = (fy as f64 + 0.5) / sc;
                let a1 = if d >= 103.0 { 0.0 } else { (1.0 - d / 103.0).powi(3) };
                a0 + (a1 - a0) * wv[fx as usize]
            };
            let rd = sle::reference_with(&band, phys, &src, &at, 3, 5, (*b == Band::Top).then_some(&alpha as sle::AlphaOf<'_>));
            // Shown 1:1: the frame's band pixels are the canvas's wherever nothing is drawn over the band.
            let (mut same, mut all) = (0usize, 0usize);
            for y in band.rect[1]..band.rect[1] + band.rect[3] {
                for x in (0..w).step_by(3) {
                    let i = ((y * w + x) * 4) as usize;
                    let c = at(i64::from(x), i64::from(y));
                    all += 1;
                    if (0..3).all(|k| (f64::from(on[i + k]) / 255.0 - c[k]).abs() < 0.5 / 255.0) {
                        same += 1;
                    }
                }
            }
            println!(
                "EDGE-REF {key} {b:?}: rows {} sigma {:.1} device px at the edge; largest {:.2} mean {:.3} of 255 over {} values; last row vs its source {:.2}; shown 1:1 on {:.1} % of its pixels",
                band.rect[3],
                band.sigma_edge * band.scale,
                rd.max,
                rd.mean,
                rd.n,
                rd.end_max,
                100.0 * same as f64 / all.max(1) as f64
            );
            if rd.max > 2.0 || rd.mean > 0.5 || rd.end_max > 1.0 {
                failures.push(format!("{key} {b:?}: against the definition largest {:.2}, mean {:.3}, fade end {:.2}", rd.max, rd.mean, rd.end_max));
            }
            out.push(rd);
        }
        // The review's fix 1: the bottom show edge, drawn from the photo into its own canvas (as the side band).
        if let (Some(band), Some(show), Some(pic), Some(read)) = (l.band(Band::Bottom, e.tones[1].cur).filter(|_| l.is_show(Band::Bottom)), e.show_texture(), e.show_source_texture(), e.frame.reads[1]) {
            let (cw, _, cdata) = sle::read_tex(&gpu.device, &gpu.queue, show);
            let (pw, _, pdata) = sle::read_tex(&gpu.device, &gpu.queue, pic);
            let src = Pic { rect: read, stride: pw, data: pdata, bgra: false };
            let (bx, by) = (i64::from(band.rect[0]), i64::from(band.rect[1]));
            let at = |fx: i64, fy: i64| -> [f64; 3] {
                let i = (((fy - by) as u32 * cw + (fx - bx) as u32) * 4) as usize;
                [cdata[i], cdata[i + 1], cdata[i + 2]].map(|v| f64::from(v) / 255.0)
            };
            let rd = sle::reference(&band, phys, &src, &at, 3, 5);
            println!(
                "EDGE-REF {key} Bottom (show edge, own canvas): {:?}, rows {} sigma {:.1} device px at the edge; largest {:.2} mean {:.3} of 255 over {} values; last row vs its source {:.2}",
                band.rect,
                band.rect[3],
                band.sigma_edge * band.scale,
                rd.max,
                rd.mean,
                rd.n,
                rd.end_max
            );
            if rd.max > 2.0 || rd.mean > 0.5 || rd.end_max > 1.0 {
                failures.push(format!("{key} Bottom (show edge): against the definition largest {:.2}, mean {:.3}, fade end {:.2}", rd.max, rd.mean, rd.end_max));
            }
            out.push(rd);
        }
        if let (Some(band), Some(side), Some(pic)) = (l.band(Band::Side, e.tones[2].cur), e.side_texture(), e.side_source_texture()) {
            let (sw, _, sdata) = sle::read_tex(&gpu.device, &gpu.queue, side);
            let (pw, _, pdata) = sle::read_tex(&gpu.device, &gpu.queue, pic);
            let read = e.frame.reads[2].expect("the side band's read");
            let src = Pic { rect: read, stride: pw, data: pdata.clone(), bgra: false };
            let at = |fx: i64, fy: i64| -> [f64; 3] {
                let i = ((fy as u32 * sw + fx as u32) * 4) as usize;
                [sdata[i], sdata[i + 1], sdata[i + 2]].map(|v| f64::from(v) / 255.0)
            };
            let rd = sle::reference(&band, phys, &src, &at, 8, 9);
            // The composed picture against Slint's drawing in the viewing area right of the band, between the bars.
            let (x0, x1) = (band.rect[2], read[0] + read[2]);
            let (y0, y1) = (l.top, h - l.rect(Band::Bottom).map_or(0, |r| r[3])); // A3d: the filmstrip's band or the show edge
            // A3e (RULINGS-A3 row 2): the column right after the band is checked between the viewing area's top and bottom
            // CONTROL rows: Compare's pin labels and the control bar lie below the title bar's band, the pills above the
            // filmstrip's; 64 px of each end is left out.
            let ctl = (64.0 * l.scale).ceil() as u32;
            let (cy0, cy1) = (y0 + ctl, y1.saturating_sub(ctl));
            let (mut mx, mut sum, mut n) = (0u8, 0u64, 0u64);
            let mut all: Vec<u8> = Vec::new();
            let mut first: Vec<u8> = Vec::new();
            for y in y0..y1 {
                for x in x0..x1.min(w) {
                    let i = ((y * w + x) * 4) as usize;
                    let j = (((y - read[1]) * pw + (x - read[0])) * 4) as usize;
                    let d = (0..3).map(|k| off[i + k].abs_diff(pdata[j + k])).max().unwrap_or(0);
                    mx = mx.max(d);
                    sum += u64::from(d);
                    n += 1;
                    all.push(d);
                    if x == x0 && y >= cy0 && y < cy1 {
                        // The column right after the band, in the edge-on frame: Slint's photo beside the band's end.
                        first.push((0..3).map(|k| on[i + k].abs_diff(pdata[j + k])).max().unwrap_or(0));
                    }
                }
            }
            all.sort_unstable();
            first.sort_unstable();
            let pc = |v: &[u8], q: usize| v.get((v.len().saturating_sub(1)) * q / 100).copied().unwrap_or(0);
            println!(
                "EDGE-SCENE {key}: the side band's picture vs Slint's frame past the band: p50 {} p90 {} p99 {}; the column right after the band (edge on): p50 {} p90 {} p99 {} max {}",
                pc(&all, 50), pc(&all, 90), pc(&all, 99), pc(&first, 50), pc(&first, 90), pc(&first, 99), first.last().copied().unwrap_or(0)
            );
            // A3e (RULINGS-A3 row 2): THE SEAM WHERE THE SIDE FADE ENDS. The band's last column is its picture (0.00 from it,
            // `rd.end_max`), so the column right after it, Slint's own drawing of the photo, must be that picture too: a
            // band whose picture of the photo (half A's, in Compare) is placed even a fraction of a pixel off shows a line
            // there (the review measured 13 median / 45 largest at 150 %). FALSIFIER (run): place Compare's half A half a
            // pixel off in `soft_edge_wire::side_scene` (`ox + app.get_cmp_a_x() + 0.5`): this fails at 100, 150 and 200 %.
            let worst = first.last().copied().unwrap_or(0);
            if first.is_empty() || worst > SEAM_MAX {
                failures.push(format!("{key} Side: the column right after the band is {worst} of 255 from the band's picture over {} rows (at most {SEAM_MAX})", first.len()));
            }
            println!(
                "EDGE-REF {key} Side: columns {} sigma {:.1}; largest {:.2} mean {:.3} of 255 over {} values; last column vs its source {:.2}; its picture vs Slint's photo past the band: largest {mx} mean {:.3} over {n}",
                band.rect[2],
                band.sigma_edge * band.scale,
                rd.max,
                rd.mean,
                rd.n,
                rd.end_max,
                sum as f64 / n.max(1) as f64
            );
            if rd.max > 2.0 || rd.mean > 0.5 || rd.end_max > 1.0 {
                failures.push(format!("{key} Side: against the definition largest {:.2}, mean {:.3}, fade end {:.2}", rd.max, rd.mean, rd.end_max));
            }
            out.push(rd);
        }
        out
    }

    /// Fix 1 of the new look's review (`RULINGS-NEWLOOK.md`, finding 1): THE BOTTOM SHOW EDGE LIES UNDER THE STAGE'S
    /// CONTROLS. Zoomed, the filmstrip hidden, the left pill and the info panel mounted (the window's defaults) with
    /// their frost opaque (a picture as their backdrop, as the app's frost is), the bottom show handle revealed, at 100,
    /// 125, 150, 175 and 200 %:
    /// - every pixel inside the pill's and the panel's outline (their rim and rounded corners left out) is the same
    ///   frame with no show edge, within 1 of 255 (the edge is drawn in the stage before them, so it neither blurs nor
    ///   shades them);
    /// - at 100, 150 and 200 % the band against the CPU reference of section 2 (as A3d's rows) and shown 1:1;
    /// - the grid open (its tiles reach the window's bottom): every pixel left of the stage, the tiles, their gutters and
    ///   the dock's margin, in the band's rows, is the frame with no show edge (the band covers the stage's width only);
    ///   the row right above the band is the band's own picture there (no line where the fade ends, where it meets the
    ///   grid's side band included); the side band's shade where the two overlap, and the step at the dock's edge in the
    ///   band's rows, are reported;
    /// - both show handles up at once (the pointer in the window's bottom-left corner, the grid closed, no pills): the
    ///   row right above the bottom edge is its picture, also where the left edge's image lies under it;
    /// - A/B Compare entered while the bottom edge is up (it fades out over the halves): the focused half's border in
    ///   the band's rows is the accent itself, and the row right above the band is its picture over both halves.
    ///   FALSIFIER (run): draw the single view's show edge where the old feed drew it, after the stage's controls (the
    ///   `edge-show` image moved from `stage` to after the grid dock, where the filmstrip's band image is): the pill's and
    ///   the panel's pixels are blurred and shaded.
    pub fn show_edge_under_controls(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0] {
            let phys = ((1200.0 * scale) as u32, (800.0 * scale) as u32);
            let (w, h) = phys;
            let (lw, lh) = (w as f32 / scale, h as f32 / scale);
            let r = rig(gpu, scale, phys);
            edge.attach(&r.ui);
            let at = format!("{w}x{h}@{scale}");
            let refd = [1.0f32, 1.5, 2.0].contains(&scale);
            // The controls' frost opaque: a picture as their backdrop (the app's frost is one).
            r.ui.set_blur_backdrop(picture(64, 48, 9));
            // ── 1. The pill and the info panel over the edge ──
            let s = State { name: "show-controls", zoom: 3.3, pan: (37.25, -21.5), region: true, film: false, ..BASE };
            let _ = r.draw_with(gpu, &s, Some((edge, true)));
            pointer(&r, lw / 2.0, lh - 6.0);
            edge.edge.borrow_mut().capture = refd;
            let on = settle(gpu, &r, edge, true);
            edge.edge.borrow_mut().capture = false;
            let l = edge.edge.borrow().layout().expect("a layout");
            let key = format!("{at}-show-controls");
            let ef = edge.edge.borrow().frame.clone();
            let Some(band) = l.rect(Band::Bottom).filter(|_| l.is_show(Band::Bottom) && ef.drawn[1]) else {
                failures.push(format!("{key}: the bottom show edge is not up ({:?})", ef.drawn));
                r.ui.hide().ok();
                continue;
            };
            if r.ui.get_edge_bottom().on || !r.ui.get_edge_show().on {
                failures.push(format!("{key}: the show edge is not in its own slot"));
            }
            if refd {
                // Against the definition while it is up (the canvas is let go once its handle has faded).
                let refs = band_references(gpu, edge, &l, &on, &on, phys, &key, &mut failures);
                println!("EDGE-SHOW {key}: {} bands referenced", refs.len());
            }
            pointer(&r, lw / 2.0, lh / 2.0);
            let rest = settle(gpu, &r, edge, true);
            let (ox, oy) = (r.ui.get_stage_x(), r.ui.get_content_top());
            let corner = (16.0 * scale).ceil() as u32 + 1;
            for (what, g) in [("the left pill", stage_rect(&r.ui, glass_registry::SceneHost::LeftPill.index())), ("the info panel", stage_rect(&r.ui, glass_registry::GlassId::Info.index()))] {
                let (x0, y0) = (((ox + g.x) * scale).ceil() as u32 + 1, ((oy + g.y) * scale).ceil() as u32 + 1);
                let (x1, y1) = ((((ox + g.x + g.w) * scale).floor() as u32).saturating_sub(1).min(w), (((oy + g.y + g.h) * scale).floor() as u32).saturating_sub(1).min(h));
                let (mut d, mut n, mut in_band) = (0u8, 0usize, 0usize);
                for y in y0..y1 {
                    for x in x0..x1 {
                        if (x < x0 + corner || x + corner >= x1) && (y < y0 + corner || y + corner >= y1) {
                            continue;
                        }
                        let i = (y * w + x) as usize;
                        d = d.max(diff(&on, &rest, i));
                        n += 1;
                        in_band += usize::from(y >= band[1]);
                    }
                }
                println!("EDGE-SHOW {key}: {what} ({n} px inside its outline, {in_band} of them over the band): largest {d} of 255 from the frame with no show edge");
                if n == 0 || in_band == 0 || d > 1 {
                    failures.push(format!("{key}: {what}: {d} of 255 from the frame with no show edge ({n} px, {in_band} over the band)"));
                }
            }
            // The row right above the band: the band's own picture there (the fade's end continues into the photo).
            let seam = |on: &[u8], l: &soft_edge_wire::Layout, cols: &dyn Fn(u32) -> bool| -> (u8, usize) {
                let e = edge.edge.borrow();
                let (Some(pic), Some(read), Some(b)) = (e.show_source_texture(), e.frame.reads[1], l.rect(Band::Bottom)) else { return (u8::MAX, 0) };
                let (pw, _, pdata) = sle::read_tex(&gpu.device, &gpu.queue, pic);
                let y = b[1] - 1;
                let (mut worst, mut n, mut at) = (0u8, 0usize, 0u32);
                for x in b[0]..b[0] + b[2] {
                    if !cols(x) {
                        continue;
                    }
                    let i = ((y * w + x) * 4) as usize;
                    let j = (((y - read[1]) * pw + (x - read[0])) * 4) as usize;
                    let d = (0..3).map(|k| on[i + k].abs_diff(pdata[j + k])).max().unwrap_or(0);
                    if d > worst {
                        (worst, at) = (d, x);
                    }
                    n += 1;
                }
                if worst > SEAM_MAX {
                    println!("  seam: largest {worst} at column {at} of row {y}");
                }
                (worst, n)
            };
            // ── 2. The grid open: its tiles end in a sharp cut at the window's bottom ──
            r.ui.set_raw_open(false);
            r.ui.set_info_open(false);
            let s = State { name: "show-grid", zoom: 2.7, pan: (-3.5, 41.0), region: true, grid: true, grid_scroll: 47.0, film: false, ..BASE };
            pointer(&r, lw * 0.75, lh / 2.0);
            let rest = r.draw_with(gpu, &s, Some((edge, true)));
            let sx = (r.ui.get_stage_x() * scale).round() as u32;
            pointer(&r, (r.ui.get_stage_x() + lw) / 2.0, lh - 6.0);
            let on = settle(gpu, &r, edge, true);
            let l = edge.edge.borrow().layout().expect("a layout");
            let key = format!("{at}-show-grid");
            match l.rect(Band::Bottom).filter(|_| l.is_show(Band::Bottom)) {
                Some(b) if b[0] == sx && b[0] + b[2] == w => {
                    let mut d = 0u8;
                    for y in b[1]..h {
                        for x in 0..sx {
                            d = d.max(diff(&on, &rest, (y * w + x) as usize));
                        }
                    }
                    let (worst, n) = seam(&on, &l, &|_| true);
                    let side = l.rect(Band::Side).map_or(0, |s| s[2]);
                    let step = |px: &[u8]| (b[1]..h).map(|y| diff_at(px, w, sx - 1, y, sx, y)).max().unwrap_or(0);
                    let side_l = l.side.map_or(0.0, |s| s.1);
                    let u = 1.0 - (f64::from(sx) + 0.5) / f64::from(scale) / f64::from(side_l);
                    println!(
                        "EDGE-SHOW {key}: band {b:?} (the stage from {sx}); left of the stage in the band's rows {d} of 255 from the frame with no show edge; the row above the band vs its picture {worst} over {n} px (the side band ends at {side}, overlapping the show edge by {} columns, its shade there at most {:.4}); the step at the dock's edge in the band's rows {} (with no show edge {})",
                        side.saturating_sub(sx),
                        0.75 * u.clamp(0.0, 1.0).powi(2) * (3.0 - 2.0 * u.clamp(0.0, 1.0)),
                        step(&on),
                        step(&rest)
                    );
                    if d > 1 || n == 0 || worst > SEAM_MAX {
                        failures.push(format!("{key}: left of the stage {d} of 255 off; the row above the band {worst} from its picture over {n} px"));
                    }
                }
                other => failures.push(format!("{key}: the bottom show edge is {other:?}, not the stage's width from {sx}")),
            }
            // ── 3. Both show handles up: the pointer in the bottom-left corner, the grid closed ──
            let s = State { name: "show-corner", zoom: 3.3, pan: (37.25, -21.5), region: true, film: false, ..BASE };
            pointer(&r, lw / 2.0, lh / 2.0);
            let _ = r.draw_with(gpu, &s, Some((edge, true)));
            pointer(&r, 30.0, lh - 6.0);
            let on = settle(gpu, &r, edge, true);
            let l = edge.edge.borrow().layout().expect("a layout");
            let key = format!("{at}-show-corner");
            if !l.is_show(Band::Bottom) || !l.is_show(Band::Side) {
                failures.push(format!("{key}: both show edges up? bottom {} side {}", l.is_show(Band::Bottom), l.is_show(Band::Side)));
            } else {
                let side = l.rect(Band::Side).map_or(0, |s| s[2]);
                let (worst, n) = seam(&on, &l, &|_| true);
                let (under, nu) = seam(&on, &l, &|x| x < side);
                println!("EDGE-SHOW {key}: the row above the bottom edge vs its picture {worst} over {n} px; where the left edge's image lies under it {under} over {nu} px");
                if n == 0 || nu == 0 || worst > SEAM_MAX {
                    failures.push(format!("{key}: the row above the bottom edge {worst} from its picture over {n} px ({under} over {nu} under the left edge)"));
                }
            }
            // ── 4. A/B Compare entered while the bottom edge is up: it fades out over the halves ──
            let s = State { name: "show-compare", zoom: 3.1, region: true, film: false, ..BASE };
            pointer(&r, lw / 2.0, lh / 2.0);
            let _ = r.draw_with(gpu, &s, Some((edge, true)));
            pointer(&r, lw / 2.0, lh - 6.0);
            let _ = settle(gpu, &r, edge, true);
            r.ui.set_compare(true);
            r.ui.set_cmp_focus(1);
            r.ui.set_region_active(false);
            r.ui.set_region_a_active(true);
            r.ui.set_region_b_active(true);
            r.ui.set_cmp_pan_fx(-0.9);
            r.ui.set_cmp_pan_fy(0.55);
            let frame = |dt: Duration| {
                CLOCK.with(|c| c.set(c.get() + dt));
                slint::platform::update_timers_and_animations();
                edge.before(&r.ui, true);
                r.adapter.renderer.render_to_texture(&r.target).expect("render");
                edge.after();
                read_rgba(gpu, &r.target)
            };
            let on = frame(Duration::from_millis(1));
            let l = edge.edge.borrow().layout().expect("a layout");
            let key = format!("{at}-show-compare");
            let ef = edge.edge.borrow().frame.clone();
            match l.rect(Band::Bottom).filter(|_| l.is_show(Band::Bottom) && ef.drawn[1]) {
                Some(b) => {
                    // Half B's focus border (2 px, the accent): every device pixel wholly inside it, in the band's rows,
                    // is the accent itself (not blurred, not shaded).
                    let hw = r.ui.get_cmp_hw();
                    let bx = r.ui.get_stage_x() + r.ui.get_cmp_b_left();
                    let (c0, c1) = ((bx * scale).ceil() as u32, ((bx + 2.0) * scale).floor() as u32);
                    let a = rgba(r.ui.global::<Theme>().get_accent());
                    // Above the handle (it sits over the halves' meeting at the window's middle, 12 to 40 px up).
                    let mut d = 0u8;
                    for y in b[1]..h - (44.0 * scale).ceil() as u32 {
                        for x in c0..c1 {
                            let i = ((y * w + x) * 4) as usize;
                            d = d.max((0..3).map(|k| on[i + k].abs_diff(a[k])).max().unwrap_or(0));
                        }
                    }

                    // The row above the band, inside each half (3 px clear of their borders and the gap).
                    let ax1 = ((r.ui.get_stage_x() + hw - 3.0) * scale) as u32;
                    let bx0 = ((bx + 3.0) * scale) as u32;
                    let ax0 = ((r.ui.get_stage_x() + 3.0) * scale) as u32;
                    // The zoomed region tiles' own edges are left out: where a tile begins, the composed picture blends its
                    // first column by box coverage, a fraction of a pixel from the renderer's edge (known issue SE-K3).
                    let sc = soft_edge_wire::show_scene(&r.ui, false, &soft_edge_wire::layout_of(&r.ui));
                    let tile_edges: Vec<f32> = [&sc.photo, &sc.photo_b]
                        .iter()
                        .filter_map(|p| p.as_ref().and_then(|p| p.region.as_ref().map(|r| r.1)))
                        .flat_map(|t| [t[0], t[0] + t[2]])
                        .collect();
                    let off_tile = |x: u32| tile_edges.iter().all(|e| (x as f32 + 0.5 - e).abs() > 2.0);
                    let (worst, n) = seam(&on, &l, &|x| off_tile(x) && ((x >= ax0 && x < ax1) || (x >= bx0 && x + (3.0 * scale) as u32 + 1 < w)));
                    println!("EDGE-SHOW {key}: half B's border (columns {c0}..{c1}) in the band's rows {d} of 255 from the accent; the row above the band vs its picture {worst} over {n} px");
                    if c1 <= c0 || d > 1 || n == 0 || worst > SEAM_MAX {
                        failures.push(format!("{key}: half B's border {d} from the accent ({c0}..{c1}); the row above the band {worst} over {n} px"));
                    }
                }
                None => failures.push(format!("{key}: the bottom show edge did not stay up over Compare's halves while it fades ({:?})", ef.drawn)),
            }
            let _ = frame(Duration::from_secs(60));
            r.ui.set_compare(false);
            r.ui.set_raw_open(true);
            r.ui.set_info_open(true);
            r.ui.set_blur_backdrop(Image::default());
            pointer(&r, lw / 2.0, lh / 2.0);
            r.ui.hide().ok();
        }
        failures
    }

    /// The review's fix 5: A SHOW EDGE KEEPS ITS TEXTURES BETWEEN REVEALS. The grid closed, the left show handle revealed,
    /// the pointer gone, 30 frames, revealed again: the second reveal makes no texture (`EdgeGpu::allocs`), the first
    /// made some; after `KEEP_WORK` with no reveal, one frame lets every one of them go (canvas, picture, work textures);
    /// in fullscreen they go at once. The same for the bottom show edge (the filmstrip hidden). At rest with a show edge up
    /// no read-back and no poll (A3d's `rest_polls`, unchanged).
    /// FALSIFIER (run): let go of a show edge's textures on the first frame it is not drawn (`KEEP_WORK` zero): the second
    /// reveal makes them again.
    fn kept(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        let (scale, phys) = (1.5f32, (1800u32, 1200u32));
        let (lw, lh) = (phys.0 as f32 / scale, phys.1 as f32 / scale);
        let r = rig(gpu, scale, phys);
        edge.attach(&r.ui);
        let frame = || {
            CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
            slint::platform::update_timers_and_animations();
            edge.before(&r.ui, true);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            edge.after();
            let _ = edge.edge.borrow_mut().collect(false);
        };
        let side_s = State { name: "kept-side", zoom: 3.3, pan: (37.25, -21.5), region: true, ..BASE };
        let show_s = State { name: "kept-show", zoom: 3.3, pan: (37.25, -21.5), region: true, film: false, ..BASE };
        for (what, s, at, k) in [("the left show edge", side_s, (8.0f32, lh / 2.0), 0usize), ("the bottom show edge", show_s, (lw / 2.0, lh - 6.0), 1)] {
            pointer(&r, lw * 0.75, lh / 2.0);
            let _ = r.draw_with(gpu, &s, Some((edge, true)));
            std::thread::sleep(soft_edge_wire::KEEP_WORK + Duration::from_millis(100));
            frame();
            let a0 = edge.edge.borrow().allocs[k];
            pointer(&r, at.0, at.1);
            let _ = settle(gpu, &r, edge, true);
            let a1 = edge.edge.borrow().allocs[k];
            pointer(&r, lw * 0.75, lh / 2.0);
            let _ = settle(gpu, &r, edge, true);
            for _ in 0..30 {
                frame();
            }
            let h = edge.edge.borrow().side_held();
            let kept_now = if k == 0 { (h.textures, h.work_bytes) } else { (h.show_textures, h.show_work_bytes) };
            pointer(&r, at.0, at.1);
            let _ = settle(gpu, &r, edge, true);
            let a2 = edge.edge.borrow().allocs[k];
            pointer(&r, lw * 0.75, lh / 2.0);
            let _ = settle(gpu, &r, edge, true);
            std::thread::sleep(soft_edge_wire::KEEP_WORK + Duration::from_millis(100));
            frame();
            let h = edge.edge.borrow().side_held();
            let after = if k == 0 { (h.textures, h.work_bytes) } else { (h.show_textures, h.show_work_bytes) };
            println!(
                "EDGE-KEPT {what}: the first reveal made {} textures, the second (30 frames later) {}; held between them {} textures and {:.1} MB of work textures; after {} s with no reveal {} and {:.1} MB",
                a1 - a0,
                a2 - a1,
                kept_now.0,
                kept_now.1 as f64 / 1e6,
                soft_edge_wire::KEEP_WORK.as_secs(),
                after.0,
                after.1 as f64 / 1e6
            );
            if a1 == a0 || a2 != a1 || kept_now.0 != 2 || kept_now.1 == 0 || after != (0, 0) {
                failures.push(format!("kept {what}: first reveal {} allocations, second {}, held {kept_now:?}, after the wait {after:?}", a1 - a0, a2 - a1));
            }
            // Fullscreen: everything goes at once.
            pointer(&r, at.0, at.1);
            let _ = settle(gpu, &r, edge, true);
            pointer(&r, lw * 0.75, lh / 2.0);
            let _ = settle(gpu, &r, edge, true);
            let fs = State { immersive: true, ..s };
            let _ = r.draw_with(gpu, &fs, Some((edge, false)));
            let h = edge.edge.borrow().side_held();
            let gone = if k == 0 { (h.textures, h.work_bytes) } else { (h.show_textures, h.show_work_bytes) };
            if gone != (0, 0) {
                failures.push(format!("kept {what}: in fullscreen still held {gone:?}"));
            }
        }
        pointer(&r, lw * 0.75, lh / 2.0);
        r.ui.hide().ok();
        failures
    }

    /// The generated picture `picture(w, h, seed)` as a GPU texture, as the app's photos and zoom tiles are
    /// (`tick::import_texture`): every other row here draws CPU pictures.
    fn texture_picture(gpu: &Gpu, w: u32, h: u32, seed: u32) -> Image {
        let px = picture(w, h, seed).to_rgba8().expect("a picture with pixels");
        gpu_picture(gpu, &px)
    }

    fn gpu_picture(gpu: &Gpu, px: &SharedPixelBuffer<Rgba8Pixel>) -> Image {
        use wgpu::util::DeviceExt;
        let tex = gpu.device.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: Some("stage-look-photo-texture"),
                size: wgpu::Extent3d { width: px.width(), height: px.height(), depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            px.as_bytes(),
        );
        Image::try_from(tex).expect("a texture wraps into an image")
    }

    /// A photo change with four reads in flight. The ordinary tick frees the ring and wakes a still screen once.
    /// Both cached bands must copy the new mean without another blur, then ease to the free-ring reference and stop.
    fn owed(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        let r = rig(gpu, 1.0, (1200, 800));
        edge.attach(&r.ui);
        let solid = |colour| {
            let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(90, 60);
            pixels.make_mut_slice().fill(colour);
            gpu_picture(gpu, &pixels)
        };
        let a = solid(Rgba8Pixel { r: 210, g: 25, b: 30, a: 255 });
        let b = solid(Rgba8Pixel { r: 20, g: 40, b: 220, a: 255 });
        let set_photo = |image: &Image| {
            r.ui.set_photo(image.clone());
            r.ui.set_region_photo(image.clone());
        };
        let draw = || {
            CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
            slint::platform::update_timers_and_animations();
            edge.before(&r.ui, true);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            edge.after();
        };
        let tick = || {
            // Timing is controlled here: the GPU finished these frames, but only this tick recycles their slots.
            gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU settled");
            edge.edge.borrow_mut().collect(true)
        };
        let settle = || {
            for frames in 1..=150 {
                draw();
                let after_render = edge.edge.borrow().easing();
                if !tick() && !after_render {
                    return frames;
                }
                std::thread::sleep(Duration::from_millis(8));
            }
            panic!("edge kept asking for frames");
        };
        let side = states().into_iter().find(|s| s.name == "zoom-grid").expect("zoom-grid");
        let show = State { name: "textured-show", zoom: 3.3, pan: (37.25, -21.5), region: true, film: false, ..BASE };
        for (band, state) in [(Band::Side, side), (Band::Bottom, show)] {
            let n = band as usize;
            pointer(&r, 900.0, 400.0);
            let _ = r.draw_with(gpu, &state, Some((edge, true)));
            if band == Band::Bottom {
                pointer(&r, 600.0, 794.0);
            }
            tick();
            set_photo(&b);
            settle();
            let reference = edge.edge.borrow().tones[n].target;
            set_photo(&a);
            settle();
            let old = edge.edge.borrow().tones[n].target;
            assert!((old[0] - reference[0]).abs() > 0.05, "{band:?}: the reference photos must differ");
            let redrawn = || {
                let e = edge.edge.borrow();
                if band == Band::Side { e.frame.side_redrawn } else { e.frame.show_redrawn }
            };
            for _ in 0..4 {
                draw();
            }
            assert_eq!(edge.edge.borrow().reads_in_flight(), 4);
            let reads = edge.edge.borrow().reads;
            set_photo(&b);
            draw();
            assert!(redrawn(), "{band:?}: the new photo must draw the band");
            assert_eq!(edge.edge.borrow().reads, reads);

            let wake = tick();
            let repeated = tick();
            if !wake || repeated {
                failures.push(format!("owed {band:?}: freeing a slot must request exactly one frame; got {wake}, {repeated}"));
            }
            // Draw the first frame even when the wake is missing, so the copy path is checked independently.
            draw();
            assert!(!redrawn(), "{band:?}: the retry redrew the blur");
            let changed = tick();
            let tone = edge.edge.borrow().tones[n];
            if !changed || tone.target != reference || tone.settled() {
                failures.push(format!("owed {band:?}: before {old:?}, after retry {:?}, expected {reference:?} and easing", tone.target));
            }
            let frames = settle();
            let final_tone = edge.edge.borrow().tones[n];
            let quiet = !tick() && !edge.edge.borrow().easing() && edge.edge.borrow().reads_in_flight() == 0;
            println!("EDGE-OWED {band:?}: wake {wake}, repeated wake {repeated}, target {:?}, expected {reference:?}, {frames} settling frames, quiet {quiet}", tone.target);
            if final_tone.target != reference || !final_tone.settled() || !quiet {
                failures.push(format!("owed {band:?}: did not stop at the new photo's tone"));
            }
        }
        r.ui.hide().ok();
        failures
    }

    /// Job 3 of 18 November 2026 (the laptop's small fixes, change 0): A PHOTO ON THE GPU KEEPS THE SIDE BAND AND THE
    /// SHOW EDGE. With the slots drained between draws, the marker bands' means come back in every frame. The app's photo and zoom tile
    /// are GPU textures, whose `slint::Image` never equals itself in Slint 1.17 (`ImageInner::eq` has no arm for a
    /// texture), and outside Compare its four Compare pictures are empty (two empty pictures are never equal there
    /// either); every other row draws CPU pictures, which compare by their buffer. So here the photo and its tile are
    /// textures and Compare's four empty, as in the app. Zoomed with the grid open, after the tones settle, 600 still
    /// frames: the side band is drawn 0 times (its key compares its pictures by identity, `soft_edge_wire::Picture`), and
    /// the means are read back in every frame with a device poll each (600 and 600, as at c5f80d6): the key under the
    /// bands (`UnderKey`) keeps Slint's own `==` and so differs in every frame, which is what keeps the tone following
    /// what that key does not hold (the Library's roll, a thumbnail landing under the title bar, a change of theme, the
    /// loading scrim; see its comment). A new photo texture (and tile) draws the side band again in the next frame,
    /// and it is kept again once the tones settle. Then the filmstrip hidden and the bottom show handle revealed: 300
    /// still frames draw the show edge 0 times, with 300 reads and 300 polls.
    /// FALSIFIERS (run): at c5f80d6, where every key compared `slint::Image` with `==`, the side band drawn in each of the
    /// 600 frames and the show edge in each of the 300; with `UnderKey` compared by identity (change 0 as first built),
    /// 0 reads and 0 polls. The companion `owed` check withholds collection across a photo switch.
    fn textured(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        let (scale, phys) = (1.5f32, (1800u32, 1200u32));
        let (lw, lh) = (phys.0 as f32 / scale, phys.1 as f32 / scale);
        let r = rig(gpu, scale, phys);
        edge.attach(&r.ui);
        r.ui.set_photo(texture_picture(gpu, 1500, 1000, 1));
        r.ui.set_region_photo(texture_picture(gpu, 900, 700, 2));
        r.ui.set_photo_a(Image::default());
        r.ui.set_photo_b(Image::default());
        r.ui.set_region_photo_a(Image::default());
        r.ui.set_region_photo_b(Image::default());
        // One frame: (the side band drawn again, the show edge drawn again).
        let frame = || {
            CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
            slint::platform::update_timers_and_animations();
            edge.before(&r.ui, true);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            edge.after();
            let _ = edge.edge.borrow_mut().collect(false);
            let f = edge.edge.borrow().frame.clone();
            (f.side_redrawn, f.show_redrawn)
        };
        let counts = || {
            let e = edge.edge.borrow();
            (e.reads, e.polls)
        };
        // The tones settled: ten frames in a row with no tone easing, at most 5 s (the reads never stop here).
        let settle_quiet = || {
            let (t0, mut quiet) = (std::time::Instant::now(), 0);
            while quiet < 10 && t0.elapsed() < Duration::from_secs(5) {
                let _ = frame();
                quiet = if edge.edge.borrow().easing() { 0 } else { quiet + 1 };
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let s = states().into_iter().find(|s| s.name == "zoom-grid").expect("zoom-grid");
        pointer(&r, lw * 0.75, lh / 2.0);
        let _ = r.draw_with(gpu, &s, Some((edge, true)));
        settle_quiet();
        let (r0, p0) = counts();
        let side = (0..600).filter(|_| frame().0).count();
        let (r1, p1) = counts();
        println!("EDGE-TEXTURED at rest, the photo and its tile on the GPU, 600 frames: the side band drawn {side} times, {} means read back, {} device polls by the edge", r1 - r0, p1 - p0);
        if side != 0 || r1 - r0 != 600 || p1 - p0 != 600 {
            failures.push(format!("textured: at rest the side band drawn {side} times, {} reads and {} polls in 600 frames (the app's: 0, 600, 600)", r1 - r0, p1 - p0));
        }
        r.ui.set_photo(texture_picture(gpu, 1500, 1000, 7));
        r.ui.set_region_photo(texture_picture(gpu, 900, 700, 8));
        let again = frame().0;
        settle_quiet();
        let kept_again = (0..60).filter(|_| frame().0).count();
        println!("EDGE-TEXTURED a new photo texture: the side band drawn again in the next frame: {again}; then drawn {kept_again} times in 60 still frames");
        if !again || kept_again != 0 {
            failures.push(format!("textured: a new photo texture drew the side band again {again}, then {kept_again} times in 60 still frames"));
        }
        // The bottom show edge (the filmstrip hidden, its handle revealed).
        let show_s = State { name: "textured-show", zoom: 3.3, pan: (37.25, -21.5), region: true, film: false, ..BASE };
        let _ = r.draw_with(gpu, &show_s, Some((edge, true)));
        pointer(&r, lw / 2.0, lh - 6.0);
        let _ = settle(gpu, &r, edge, true);
        settle_quiet();
        let up = edge.edge.borrow().layout().is_some_and(|l| l.is_show(Band::Bottom));
        let (r2, p2) = counts();
        let show = (0..300).filter(|_| frame().1).count();
        let (r3, p3) = counts();
        println!("EDGE-TEXTURED at rest with the bottom show edge up ({up}), 300 frames: the show edge drawn {show} times, {} means read back, {} device polls by the edge", r3 - r2, p3 - p2);
        if !up || show != 0 || r3 - r2 != 300 || p3 - p2 != 300 {
            failures.push(format!("textured: with the show edge up ({up}) at rest it was drawn {show} times, {} reads and {} polls in 300 frames (the app's: 0, 300, 300)", r3 - r2, p3 - p2));
        }
        pointer(&r, lw * 0.75, lh / 2.0);
        r.ui.hide().ok();
        failures
    }

    /// The review's window check, W2 and W3: A PASS OF THE EDGE THAT FAILS LEAVES A WINDOW THAT KEEPS DRAWING AND A
    /// DEVICE THAT SETTLES. Zoomed with the grid open, the edge on; then the side band's pass made to fail before a frame
    /// (`EdgeGpu::fail_next_pass`, a test-only switch: a GPU validation error in its command buffer), as the app's
    /// frame step meets it: the pass is not submitted, the edge goes off for that frame and the frame is the edge-off
    /// frame (the bars solid, the stage's old clip); thirty more frames with the edge off (the app's state after a
    /// fallback) are drawn and are the same; a bounded wait for the device returns at once, and no read-back of the
    /// edge is left waiting (the closing app waits for the device: W3); with the edge on again all three bands draw.
    /// The same for the bottom show edge's pass.
    /// FALSIFIER (run): submit the pass's command buffer whatever the scope says (`submit_checked` handing the buffer to
    /// the queue in its error arm).
    fn failing(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        let r = rig(gpu, 1.5, (1800, 1200));
        edge.attach(&r.ui);
        let frame = |on: bool| {
            CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
            slint::platform::update_timers_and_animations();
            edge.before(&r.ui, on);
            r.adapter.renderer.render_to_texture(&r.target).expect("render");
            edge.after();
            let _ = edge.edge.borrow_mut().collect(false);
            read_rgba(gpu, &r.target)
        };
        let side = states().into_iter().find(|s| s.name == "zoom-grid").expect("zoom-grid");
        let show = State { name: "show-failing", zoom: 3.3, pan: (37.25, -21.5), region: true, film: false, ..BASE };
        for (what, s, at) in [("the side band", side, None), ("the show handle's edge", show, Some((600.0f32, 794.0f32)))] {
            pointer(&r, 900.0, 400.0);
            let _ = r.draw_with(gpu, &s, Some((edge, false)));
            if let Some((x, y)) = at {
                let _ = r.draw_with(gpu, &s, Some((edge, true)));
                pointer(&r, x, y);
            }
            // The edge-off frame of this state (the bars solid, the old clip), the pointer where it will be.
            let off = settle(gpu, &r, edge, false);
            // The same moment with the edge simply switched off (no failure): what the failed frame must be.
            let _ = settle(gpu, &r, edge, true);
            let plain = frame(false);
            let _ = settle(gpu, &r, edge, true);
            edge.failed.borrow_mut().clear();
            {
                let mut e = edge.edge.borrow_mut();
                e.invalidate_side();
                e.fail_next_pass = true;
            }
            let failed = frame(true);
            let why = edge.failed.borrow().clone();
            if why.len() != 1 || !why[0].contains("a GPU error drawing") {
                failures.push(format!("failing {what}: the frame's failures {why:?}"));
            }
            let differ = |px: &[u8], ground: &[u8]| (0..px.len() / 4).filter(|&p| px[p * 4..p * 4 + 3] != ground[p * 4..p * 4 + 3]).count();
            let d0 = differ(&failed, &plain);
            // Frames keep coming: thirty more with the edge off, then the controls' own fades settle; the edge-off frame.
            for _ in 0..30 {
                let _ = frame(false);
            }
            let later = differ(&settle(gpu, &r, edge, false), &off);
            let t0 = std::time::Instant::now();
            let waited = gpu.device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(Duration::from_secs(5)) });
            let _ = edge.edge.borrow_mut().collect(false);
            let busy = edge.edge.borrow().reads_in_flight();
            println!(
                "EDGE-FAILING {what}: {why:?}; that frame {d0} px from the same moment with the edge switched off; after 30 more frames {later} px from the edge-off frame; the device settled in {:.1} ms ({}), read-backs left waiting {busy}",
                t0.elapsed().as_secs_f64() * 1e3,
                if waited.is_ok() { "ok" } else { "timed out" }
            );
            if d0 > 0 || later > 0 || waited.is_err() || busy > 0 {
                failures.push(format!("failing {what}: that frame {d0} px off, later {later}, device {waited:?}, read-backs waiting {busy}"));
            }
            let _ = settle(gpu, &r, edge, true);
            let drawn = edge.edge.borrow().frame.drawn;
            let want = edge.edge.borrow().layout().map(|l| soft_edge_wire::BANDS.map(|b| l.rect(b).is_some()));
            if Some(drawn) != want || !edge.edge.borrow().frame.failed.is_empty() {
                failures.push(format!("failing {what}: back on, bands {drawn:?}, the layout has {want:?}"));
            }
        }
        pointer(&r, 900.0, 400.0);
        r.ui.hide().ok();
        failures
    }

    /// The review's fix 1: the share of the bottom show edge's pixels in `on` that are its canvas's, 1:1 (within half a
    /// level): 1.0 where nothing lies over the band and its image is at full strength.
    fn shown_1to1(gpu: &Gpu, edge: &EdgeRun, l: &soft_edge_wire::Layout, on: &[u8], phys: (u32, u32), skip: &dyn Fn(u32, u32) -> bool) -> f64 {
        let e = edge.edge.borrow();
        let (Some(b), Some(show)) = (l.rect(Band::Bottom).filter(|_| l.is_show(Band::Bottom)), e.show_texture()) else { return 0.0 };
        let (cw, _, c) = sle::read_tex(&gpu.device, &gpu.queue, show);
        let (mut same, mut all) = (0usize, 0usize);
        for y in b[1]..b[1] + b[3] {
            for x in (b[0]..b[0] + b[2]).step_by(3) {
                if skip(x, y) {
                    continue;
                }
                let i = ((y * phys.0 + x) * 4) as usize;
                let j = (((y - b[1]) * cw + (x - b[0])) * 4) as usize;
                all += 1;
                same += usize::from((0..3).all(|k| on[i + k] == c[j + k]));
            }
        }
        same as f64 / all.max(1) as f64
    }

    /// The largest channel difference between pixel (x0, y0) and pixel (x1, y1) of one frame.
    fn diff_at(px: &[u8], w: u32, x0: u32, y0: u32, x1: u32, y1: u32) -> u8 {
        let (i, j) = (((y0 * w + x0) * 4) as usize, ((y1 * w + x1) * 4) as usize);
        (0..3).map(|k| px[i + k].abs_diff(px[j + k])).max().unwrap_or(0)
    }

    /// A glass panel over a band reads a frame that already holds the band: Settings' backdrop image (its real place
    /// in the paint order) is made a marker; its hook call copies the frame as it stands; the band pixels under the
    /// panel (where nothing but the band is drawn: the viewing area's strips the bands reach into) are the band's.
    fn probe(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        let (scale, phys) = (1.5f32, (1800u32, 1200u32));
        let r = rig(gpu, scale, phys);
        edge.attach(&r.ui);
        let s = states().into_iter().find(|s| s.name == "zoom").expect("zoom");
        r.ui.set_glass_on(true);
        r.ui.set_glass_under(2);
        r.ui.set_settings_open(true);
        let _ = r.draw_with(gpu, &s, Some((edge, true)));
        let g = glass_registry::report(&r.ui, glass_registry::GlassId::Settings).rect;
        let dev = |v: f32| (v * scale).round() as u32;
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("probe"),
            size: wgpu::Extent3d { width: dev(g.w).max(1), height: dev(g.h).max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        edge.probe.borrow_mut().tex = Some(tex.clone());
        edge.register();
        glass_registry::set_canvas(&r.ui, Image::try_from(tex).expect("probe image"));
        glass_registry::set_slot(&r.ui, glass_registry::GlassId::Settings, falcon_ui::GlassSlot {
            on: true,
            fx: g.x,
            fy: g.y,
            fw: g.w,
            fh: g.h,
            clip_x: 0,
            clip_y: 0,
            clip_w: dev(g.w) as i32,
            clip_h: dev(g.h) as i32,
            x: g.x,
            y: g.y,
            w: g.w,
            h: g.h,
            gen: 0,
        });
        let frame = r.draw_with(gpu, &s, Some((edge, true)));
        let copy = edge.probe.borrow_mut().copy.take();
        let Some((buf, row, (w, h))) = copy else {
            failures.push("probe: Settings' backdrop image was never reached".into());
            return failures;
        };
        let seen = sle::map_rows(&gpu.device, &buf, row, w, h);
        if edge.edge.borrow().frame.drawn[..2] != [true, true] {
            failures.push("probe: the bands were not drawn in the probe's frame".into());
        }
        let l = edge.edge.borrow().layout().expect("layout");
        let (cw, _, canvas) = sle::read_tex(&gpu.device, &gpu.queue, edge.edge.borrow().canvas_texture().expect("canvas"));
        let (px0, px1) = (dev(g.x), dev(g.x + g.w).min(w));
        let bar = (44.0 * scale) as u32;
        let film_top = h - (102.0 * scale) as u32;
        let (mut n, mut bad) = (0usize, 0usize);
        for (b, y0, y1) in [(Band::Top, bar.max(dev(g.y)), l.top), (Band::Bottom, h - l.film_rows, film_top)] {
            let rect = l.rect(b).expect("band");
            let cy = l.clip(b).expect("clip")[1] as u32;
            for y in y0..y1.min(dev(g.y + g.h)) {
                for x in px0..px1 {
                    let i = ((y * w + x) * 4) as usize;
                    let j = (((y - rect[1] + cy) * cw + x) * 4) as usize;
                    n += 1;
                    if (0..3).any(|k| seen[i + k] != canvas[j + k]) {
                        if bad < 4 {
                            println!("  probe ({x},{y}) {b:?}: seen {:?} band {:?} final {:?}", &seen[i..i + 4], &canvas[j..j + 4], &frame[i..i + 4]);
                        }
                        bad += 1;
                    }
                }
            }
        }
        println!("EDGE-PROBE: Settings' backdrop read the frame with the bands in it: {} of {n} band pixels under the panel as the bands drew them", n - bad);
        if n == 0 || bad > 0 {
            failures.push(format!("probe: {bad} of {n} band pixels under Settings' glass were not the band's when its backdrop was read"));
        }
        drop(frame);
        edge.probe.borrow_mut().tex = None;
        edge.register();
        r.ui.hide().ok();
        failures
    }

    /// The tone read back: each band's mean comes back a frame later and becomes the target its tone eases to.
    fn tone(gpu: &Gpu, edge: &EdgeRun) -> Vec<String> {
        let mut failures = vec![];
        let r = rig(gpu, 1.5, (1800, 1200));
        edge.attach(&r.ui);
        let s = states().into_iter().find(|s| s.name == "zoom-grid").expect("zoom-grid");
        // Drain the ring, then one frame whose means are read back.
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        edge.edge.borrow_mut().collect(false);
        edge.edge.borrow_mut().capture = true;
        let _ = r.draw_with(gpu, &s, Some((edge, true)));
        edge.edge.borrow_mut().capture = false;
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        let moved = edge.edge.borrow_mut().collect(false);
        let e = edge.edge.borrow();
        let l = e.layout().expect("layout");
        for (b, read, buf, row) in &e.captured {
            let data = sle::map_rows(&gpu.device, buf, *row, read[2], read[3]);
            let rect = l.rect(*b).expect("band");
            let mut m = [0.0f64; 3];
            let mut n = 0.0;
            for y in rect[1]..rect[1] + rect[3] {
                for x in rect[0]..rect[0] + rect[2] {
                    let i = (((y - read[1]) * read[2] + (x - read[0])) * 4) as usize;
                    for c in 0..3 {
                        m[c] += f64::from(data[i + c]) / 255.0;
                    }
                    n += 1.0;
                }
            }
            let mean = m.map(|v| (v / n) as f32);
            let want = falcon_gpu::soft_edge::tone_of_mean(mean);
            let got = e.tones[*b as usize].target;
            let d = (0..3).map(|c| (want[c] - got[c]).abs() * 255.0).fold(0.0f32, f32::max);
            println!("EDGE-TONE {b:?}: mean {mean:?} -> tone {want:?}; read back {got:?} ({d:.2} of 255 apart); easing from {:?}", e.tones[*b as usize].cur);
            if d > 2.0 {
                failures.push(format!("tone {b:?}: read back {got:?}, the band's mean gives {want:?}"));
            }
        }
        if !moved {
            failures.push("tone: the means read back did not move the tones from the starting tone".into());
        }
        drop(e);
        // Leave the tones where the frames above expect them (the starting tone).
        for t in edge.edge.borrow_mut().tones.iter_mut() {
            *t = soft_edge_wire::Tone::default();
        }
        r.ui.hide().ok();
        failures
    }

    /// The cost at 3840 x 2160, 150 %, zoomed with the grid open (all three bands): GPU time per frame (timestamps),
    /// texture samples, the flush's main-thread time, graphics memory. A3d: and the same with a show handle's edge up,
    /// the bottom one (the filmstrip hidden: the title bar's band and the show edge from one marker) and the left one
    /// (the grid closed: the title bar's and the filmstrip's bands, the show edge from the photo).
    fn p2(v: &mut [f64]) -> String {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        if v.is_empty() {
            "-".into()
        } else {
            format!("{:.3}/{:.3}", v[v.len() / 2], v[v.len() - 1])
        }
    }

    pub fn cost(gpu: &Gpu, edge: &EdgeRun) {
        let (scale, phys) = (1.5f32, (3840u32, 2160u32));
        let (lw, lh) = (phys.0 as f32 / scale, phys.1 as f32 / scale);
        let r = rig(gpu, scale, phys);
        edge.attach(&r.ui);
        let zg = states().into_iter().find(|s| s.name == "zoom-grid").expect("zoom-grid");
        let show_b = State { name: "show-bottom", zoom: 3.3, pan: (37.25, -21.5), region: true, film: false, ..BASE };
        let show_s = State { name: "show-side", zoom: 3.3, pan: (37.25, -21.5), region: true, ..BASE };
        for (s, at) in [(zg, None), (show_b, Some((lw / 2.0, lh - 6.0))), (show_s, Some((8.0, lh / 2.0)))] {
            pointer(&r, lw * 0.75, lh / 2.0);
            if let Some((x, y)) = at {
                let _ = r.draw_with(gpu, &s, Some((edge, true)));
                pointer(&r, x, y);
            }
            let (mut side, mut bands, mut flush, mut flushes) = (vec![], vec![], vec![], 0usize);
            for k in 0..70 {
                edge.edge.borrow_mut().invalidate_side();
                let _ = r.draw_with(gpu, &s, Some((edge, true)));
                let has_side = edge.edge.borrow().layout().is_some_and(|l| l.rect(Band::Side).is_some());
                if k >= 10 {
                    if let Some((sd, bd)) = edge.gpu_ms(&gpu.device, &gpu.queue, has_side) {
                        if has_side {
                            side.push(sd);
                        }
                        bands.push(bd);
                    }
                    for (f, us) in edge.flushes.borrow().iter() {
                        if *f {
                            flushes += 1;
                            flush.push(f64::from(*us));
                        }
                    }
                }
            }
            let e = edge.edge.borrow();
            let l = e.layout().expect("layout");
            let samples: Vec<(Band, bool, u64)> =
                soft_edge_wire::BANDS.iter().filter_map(|b| l.band(*b, [0.1; 3]).map(|band| (*b, l.is_show(*b), sle::samples(&band, phys)))).collect();
            let p = |v: &mut Vec<f64>| {
                v.sort_by(|a, b| a.partial_cmp(b).unwrap());
                if v.is_empty() {
                    "-".to_string()
                } else {
                    format!("{:.3}/{:.3}/{:.3}", v[v.len() / 2], v[(v.len() * 95 / 100).min(v.len() - 1)], v[v.len() - 1])
                }
            };
            let n = s.name;
            println!("EDGE-COST 3840x2160@1.5 {n}, 60 frames after 10 (the side band drawn every frame):");
            println!("EDGE-COST {n} samples per frame (band, the show edge, samples): {samples:?} (total {})", samples.iter().map(|s| s.2).sum::<u64>());
            println!("EDGE-COST {n} GPU ms p50/p95/max: top+bottom {} side {}", p(&mut bands), p(&mut side));
            println!("EDGE-COST {n} flushes for the bands: {flushes} in 60 frames; flush main-thread us p50/p95/max {}", p(&mut flush));
            println!(
                "EDGE-COST {n} graphics memory: canvases, frame copy and side picture {:.1} MB; the pass's atlases {:.1} MB",
                e.texture_bytes() as f64 / 1e6,
                e.pass_bytes() as f64 / 1e6
            );
        }
        // A7 batch 2 (ruling 7): C2's cost at 3840 x 2160, 150 %, with Settings open over a bright picture: the edge's
        // bands (GPU) with C2 and as before it, C2's six passes and its overlay (GPU, their own timestamps), and the
        // edge's main-thread time before the frame (the overlay is drawn there), 60 frames after 10.
        {
            let bright = super::stage_look_c2::near_white();
            r.ui.set_photo(bright.clone());
            r.ui.set_region_photo(bright);
            r.ui.set_settings_open(true);
            let st = State { name: "c2-cost", zoom: 1.6, ..BASE };
            pointer(&r, lw * 0.75, lh / 2.0);
            let set = gpu.device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("c2-ts"), ty: wgpu::QueryType::Timestamp, count: 4 });
            let resolve = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 32, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
            let readb = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 32, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
            let period = f64::from(gpu.queue.get_timestamp_period());
            let pq = |v: &mut Vec<f64>| {
                v.sort_by(f64::total_cmp);
                if v.is_empty() {
                    "-".to_string()
                } else {
                    format!("{:.3}/{:.3}/{:.3}", v[v.len() / 2], v[(v.len() * 95 / 100).min(v.len() - 1)], v[v.len() - 1])
                }
            };
            for (label, off) in [("with C2", false), ("before C2", true)] {
                edge.edge.borrow_mut().c2_off = off;
                edge.edge.borrow_mut().c2_row_mut().set_stamps((!off && edge.stamps.is_some()).then(|| (set.clone(), 0)));
                let _ = r.draw_with(gpu, &st, Some((edge, true)));
                let (mut bands, mut pass, mut ov, mut cpu) = (vec![], vec![], vec![], vec![]);
                for k in 0..70 {
                    CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
                    slint::platform::update_timers_and_animations();
                    let t0 = std::time::Instant::now();
                    edge.before(&r.ui, true);
                    let before_ms = t0.elapsed().as_secs_f64() * 1e3;
                    r.adapter.renderer.render_to_texture(&r.target).expect("render");
                    edge.after();
                    let _ = edge.edge.borrow_mut().collect(false);
                    if k < 10 {
                        continue;
                    }
                    cpu.push(before_ms);
                    if let Some((_, bd)) = edge.gpu_ms(&gpu.device, &gpu.queue, false) {
                        bands.push(bd);
                    }
                    if !off && edge.stamps.is_some() {
                        let mut enc = gpu.device.create_command_encoder(&Default::default());
                        enc.resolve_query_set(&set, 0..4, &resolve, 0);
                        enc.copy_buffer_to_buffer(&resolve, 0, &readb, 0, 32);
                        gpu.queue.submit([enc.finish()]);
                        readb.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
                        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
                        let t: Vec<u64> = readb.slice(..).get_mapped_range().chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
                        readb.unmap();
                        pass.push(t[1].wrapping_sub(t[0]) as f64 * period / 1e6);
                        ov.push(t[3].wrapping_sub(t[2]) as f64 * period / 1e6);
                    }
                }
                let wmax = {
                    let e = edge.edge.borrow();
                    let l = e.layout().expect("layout");
                    c2_shown(gpu, &e, &l).into_iter().fold(0.0, f64::max)
                };
                println!(
                    "EDGE-COST c2 3840x2160@1.5, Settings open over a near-white picture, {label} (w up to {wmax:.3}): bands GPU ms p50/p95/max {}; C2's six passes {}; its overlay {}; the edge before the frame (main thread) ms {}",
                    pq(&mut bands),
                    pq(&mut pass),
                    pq(&mut ov),
                    pq(&mut cpu)
                );
            }
            edge.edge.borrow_mut().c2_off = false;
            edge.edge.borrow_mut().c2_row_mut().set_stamps(None);
            r.ui.set_settings_open(false);
            r.ui.set_photo(picture(1500, 1000, 1));
            r.ui.set_region_photo(picture(900, 700, 2));
        }
        // The review's fix 5: the first frame of a left show edge's reveal, with its textures let go (as every reveal
        // was before) and kept (a reveal within `KEEP_WORK` of the last): the edge's main-thread time before the frame
        // (composing, the blur, the submit and any texture made) and its GPU time, five reveals each.
        let show_s = State { name: "show-side", zoom: 3.3, pan: (37.25, -21.5), region: true, ..BASE };
        pointer(&r, lw * 0.75, lh / 2.0);
        let _ = r.draw_with(gpu, &show_s, Some((edge, true)));
        for (label, cold) in [("textures let go", true), ("textures kept", false)] {
            let (mut cpu, mut gpu_t, mut made) = (vec![], vec![], 0u64);
            for _ in 0..5 {
                pointer(&r, lw * 0.75, lh / 2.0);
                let _ = settle(gpu, &r, edge, true);
                if cold {
                    std::thread::sleep(soft_edge_wire::KEEP_WORK + Duration::from_millis(100));
                    let _ = settle(gpu, &r, edge, true);
                }
                let a0 = edge.edge.borrow().allocs[0];
                pointer(&r, 8.0, lh / 2.0);
                CLOCK.with(|c| c.set(c.get() + Duration::from_millis(16)));
                slint::platform::update_timers_and_animations();
                let t0 = std::time::Instant::now();
                edge.before(&r.ui, true);
                cpu.push(t0.elapsed().as_secs_f64() * 1e3);
                r.adapter.renderer.render_to_texture(&r.target).expect("render");
                edge.after();
                if let Some((sd, _)) = edge.gpu_ms(&gpu.device, &gpu.queue, true) {
                    gpu_t.push(sd);
                }
                made += edge.edge.borrow().allocs[0] - a0;
            }
            println!(
                "EDGE-COST reveal of the left show edge, {label}: main thread before the frame ms p50/max {}; its GPU ms p50/max {}; textures made {made} in 5 reveals",
                p2(&mut cpu),
                p2(&mut gpu_t)
            );
        }
        r.ui.hide().ok();
    }
}

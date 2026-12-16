//! THE TITLE BAR'S PICKS IN ITS TWO WAYS (the fix round's job 2, 24 November 2026; Settings, DEVELOPER, "Title bar"). The
//! owner, 22 November 2026: "1A(but the buttons for opening panels like settings' active state stays flat like the active
//! folder highlighting in filepath); 2C; 3D(overrides 1A if conflict)"; 24 November 2026: 'For "The glass of the small
//! pieces in Glass pills", I previously chosen C but now I want to swap to D(flat and quiet: no bend, a quarter of the lit
//! edge, no shadow); and for the dark pills mode the small buttons are confirmed to be flat similar to the old design
//! before the new file path', and 'for "small buttons", they are all buttons on that group (including the flag reject and
//! whatever), and also the active folder indicator becomes flat with no outline'.
//!
//! Rig rows (Slint's testing backend, no window, no GPU) that read each picked value from the drawn window: the fills of
//! the drawn rectangles (the window's item tree), and for the glass of the bar's small pieces the tile the app plans from
//! the window's published pieces (`ShapeRow::apply_title_bar`). What a person SEES is drawn by the look lane
//! (`platform-tests/stage_look_tbways.rs`). A child of `title_bar_ways_tests.rs`: its window (`glass_app`) and its row of
//! folders (`row`, `coast`, `items`).

use i_slint_core::item_tree::ItemRc;
use slint::{Color, ComponentHandle, Model};

use super::{all, coast, glass_app, items, planned, row, R};
use crate::glass_backdrop::{self, bar_glass, ShapeRow};
use crate::glass_trial::{materials_for, TrialValues};
use crate::glass_wire_tests::items_with_id;
use crate::test_rig::hover;
use crate::ui;

/// The title bar's light blue: the accent `#3f8cff` at 22 % (0x38; the owner's pick of 24 November 2026, variant B).
fn light_blue() -> Color {
    Color::from_argb_u8(0x38, 0x3f, 0x8c, 0xff)
}

/// A drawn rectangle's place in the window, its fill and its border's width.
fn drawn(item: &ItemRc) -> (R, Color, f32) {
    use i_slint_core::items::{BasicBorderRectangle, BorderRectangle, Rectangle};
    let g = item.geometry();
    let o = item.map_to_window(g.origin);
    let r = (o.x, o.y, g.width(), g.height());
    if let Some(b) = item.downcast::<BorderRectangle>() {
        let b = b.as_pin_ref();
        return (r, b.background().color(), b.border_width().get());
    }
    if let Some(b) = item.downcast::<BasicBorderRectangle>() {
        let b = b.as_pin_ref();
        return (r, b.background().color(), b.border_width().get());
    }
    let b = item.downcast::<Rectangle>().expect("a rectangle");
    (r, b.as_pin_ref().background().color(), 0.0)
}

/// Every drawn rectangle an id names, with an area (the hidden measuring row's items have none), left to right.
fn drawn_by_id(app: &ui::MainWindow, id: &str) -> Vec<(R, Color, f32)> {
    let mut v: Vec<_> = items_with_id(app, id).iter().map(drawn).filter(|d| d.0.2 > 0.0 && d.0.3 > 0.0).collect();
    v.sort_by(|a, b| a.0.0.partial_cmp(&b.0.0).unwrap());
    v
}

/// The root rectangle of every mounted `SectionChip` (the view buttons), left to right.
fn view_buttons(app: &ui::MainWindow) -> Vec<(R, Color, f32)> {
    fn walk(item: &ItemRc, out: &mut Vec<ItemRc>) {
        let n = item.element_count().unwrap_or(0);
        if (0..n).any(|k| item.element_type_names_and_ids(k).is_some_and(|v| v.iter().any(|(t, _)| t.as_str() == "SectionChip"))) {
            out.push(item.clone());
            return;
        }
        let mut c = item.first_child();
        while let Some(ch) = c {
            walk(&ch, out);
            c = ch.next_sibling();
        }
    }
    let root = i_slint_core::window::WindowInner::from_pub(app.window()).window_item_rc().expect("the window's root item");
    let mut found = Vec::new();
    walk(&root, &mut found);
    let mut v: Vec<_> = found.iter().map(drawn).filter(|d| d.0.2 > 0.0).collect();
    v.sort_by(|a, b| a.0.0.partial_cmp(&b.0.0).unwrap());
    v
}

/// The Mac's own title bar (`MacToolbarWindow`), fed the window's `toolbar-state` as the Mac's host feeds it
/// (`mac_experiment_native::create_full_bar` and its `sync_toolbar`), and its left group's washes, left to right, once
/// its eased fills have landed.
fn mac_bar_washes(app: &ui::MainWindow, mac: &ui::MacToolbarWindow) -> Vec<(R, Color, f32)> {
    fn walk(item: &ItemRc, out: &mut Vec<ItemRc>) {
        let n = item.element_count().unwrap_or(0);
        if (0..n).any(|k| item.element_type_names_and_ids(k).is_some_and(|v| v.iter().any(|(_, i)| i.as_str() == "IconBtn::barwash"))) {
            out.push(item.clone());
        }
        let mut c = item.first_child();
        while let Some(ch) = c {
            walk(&ch, out);
            c = ch.next_sibling();
        }
    }
    mac.set_state(app.get_toolbar_state());
    crate::test_rig::flush();
    let inner = i_slint_core::window::WindowInner::from_pub(mac.window());
    inner.ensure_tree_instantiated();
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1000));
    inner.ensure_tree_instantiated();
    let mut found = Vec::new();
    walk(&inner.window_item_rc().expect("the Mac bar's root item"), &mut found);
    let mut v: Vec<_> = found.iter().map(drawn).filter(|d| d.0.2 > 0.0 && d.0.3 > 0.0 && d.0.0 < 400.0).collect();
    v.sort_by(|a, b| a.0.0.partial_cmp(&b.0.0).unwrap());
    v
}

/// The pointer away from the bar, and time enough for every eased fill to land (the washes animate their colour).
fn settle(app: &ui::MainWindow) {
    hover(app, 700.0, 500.0);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1000));
    crate::test_rig::flush();
}

fn same(a: R, b: R) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01 && (a.2 - b.2).abs() < 0.01 && (a.3 - b.3).abs() < 0.01
}

/// THE BAR'S CHOSEN PIECES ARE ONE FLAT LIGHT BLUE in "Glass pills" and "Dark pills", and "Today" keeps the soft accent:
/// the lit filmstrip and grid buttons, the lit Settings, Browse speed, Review and A/B Compare buttons' washes and the
/// switch's chosen half are each filled `Theme.accent-title-bar` (the accent at 22 %), with no border and no glass piece
/// under or over them in way B (way A keeps each view button's own glass under its fill: a view button IS a glass piece
/// there). The folder button is lit the same way while the Folders panel is open, and only then. The Notifications
/// bell's lit wash stays the soft accent in every way (no word of the owner's names it). (The active folder has no piece: `the_active_folder_is_its_name_in_semibold_with_no_piece`.)
///
/// FALSIFIERS: `chosen-fill: Theme.accent-soft` (toolbar.slint): the panel buttons stay 16 % in ways A and B;
/// `accent-title-bar: #3f8cff66` (theme.slint, the picks job's 40 %): the token is not 22 %;
/// `root.way != 0 && root.on ? Theme.accent-soft` (`SectionChip`, hud.slint): the lit view buttons stay 16 %; the thumb's
/// `root.way != 0 ? Theme.accent-soft` (library_bar.slint): the switch stays 16 %; `active-fill: root.chosen-fill;` on
/// the bell's `IconBtn`: the bell turns 22 %; the folder button's `active: root.folders-open;` taken out (toolbar.slint):
/// its wash stays clear with the Folders panel open. On the Mac's own title bar (`MacToolbarWindow`, fed the window's
/// `toolbar-state` as the Mac's host feeds it): `folders-open` taken out of `toolbar-state` (main_window.slint,
/// `checks207-red1`) or out of the bar's `MainToolbar` (mac_toolbar.slint, `checks207-red2`): "the Mac's bar lights the
/// folder button while the Folders panel is open".
#[test]
fn the_bar_s_chosen_pieces_are_one_flat_light_blue_in_both_ways() {
    for way in [0, 1, 2] {
        let app = glass_app(way);
        let theme = app.global::<ui::Theme>();
        assert_eq!(theme.get_accent_title_bar(), light_blue(), "the title bar's light blue is the accent at 22 %");
        let want = if way == 0 { theme.get_accent_soft() } else { light_blue() };
        app.set_film_visible(true);
        app.set_grid_open(true);
        app.set_settings_open(true);
        app.set_loading_open(true);
        app.set_sel_open(true);
        app.set_notif_open(true);
        row(&app, &coast(), None);
        settle(&app);
        // The view buttons: filmstrip and grid lit, the Library button never.
        let v = view_buttons(&app);
        assert_eq!(v.len(), 3, "way {way}: filmstrip, grid, Library ({v:?})");
        for (k, name) in [(0, "filmstrip"), (1, "grid")] {
            assert_eq!((v[k].1, v[k].2), (want, 0.0), "way {way}: the lit {name} button's fill and border");
        }
        // The bar's washes, left to right: Settings, Browse speed, the folder button, Review, Compare on the left; the bell lit on the
        // right (the window's own buttons, when the window draws them, are never lit).
        let washes = drawn_by_id(&app, "IconBtn::barwash");
        let left: Vec<_> = washes.iter().filter(|w| w.0.0 < 400.0).collect();
        assert_eq!(left.len(), 5, "way {way}: the left group's five washes ({left:?})");
        for (k, name) in [(0, "Settings"), (1, "Browse speed"), (3, "Review")] {
            assert_eq!(left[k].1, want, "way {way}: the lit {name} button's wash");
        }
        assert_eq!(left[2].1.alpha(), 0, "way {way}: the folder button is not lit while the Folders panel is closed");
        assert_eq!(left[4].1.alpha(), 0, "way {way}: A/B Compare is not lit before Compare is on");
        let lit_right: Vec<_> = washes.iter().filter(|w| w.0.0 > 720.0 && w.1.alpha() != 0).collect();
        assert_eq!(lit_right.len(), 1, "way {way}: the bell alone is lit on the right ({lit_right:?})");
        assert_eq!(lit_right[0].1, theme.get_accent_soft(), "way {way}: the bell's lit wash stays the soft accent");
        if way == 2 {
            assert!(planned(&app).is_empty(), "Dark pills: no glass piece anywhere on the bar ({:?})", planned(&app));
        }
        // The Folders panel open: its button lit like its neighbours' (the owner, 7 December 2026: "the folder button
        // icon did not highlight like the rest (settings, etc.) when the folder panel is open. fix it"). The panel
        // closes the three others, so their washes go.
        app.set_notif_open(false);
        app.set_folders_panel_open(true);
        settle(&app);
        let washes = drawn_by_id(&app, "IconBtn::barwash");
        let left: Vec<_> = washes.iter().filter(|w| w.0.0 < 400.0).collect();
        assert_eq!(left.len(), 5, "way {way}, the Folders panel open: the left group's five washes ({left:?})");
        assert_eq!(left[2].1, want, "way {way}: the lit folder button's wash while the Folders panel is open");
        for (k, name) in [(0, "Settings"), (1, "Browse speed"), (3, "Review")] {
            assert_eq!(left[k].1.alpha(), 0, "way {way}: the Folders panel closed {name}, so its button is not lit");
        }
        // …and on the Mac's own title bar, a window of its own fed the window's state.
        let mac = ui::MacToolbarWindow::new().expect("the Mac toolbar window");
        mac.window().set_size(slint::LogicalSize::new(1440.0, 44.0));
        mac.set_host_width(1440.0);
        mac.set_host_height(44.0);
        let mac_left = mac_bar_washes(&app, &mac);
        assert_eq!(mac_left.len(), 5, "way {way}, the Mac's bar: the left group's five washes ({mac_left:?})");
        assert_ne!(mac_left[2].1.alpha(), 0, "way {way}: the Mac's bar lights the folder button while the Folders panel is open");
        app.set_folders_panel_open(false);
        settle(&app);
        let washes = drawn_by_id(&app, "IconBtn::barwash");
        let left: Vec<_> = washes.iter().filter(|w| w.0.0 < 400.0).collect();
        assert_eq!(left[2].1.alpha(), 0, "way {way}: the folder button is not lit once its panel is closed");
        let mac_left = mac_bar_washes(&app, &mac);
        assert_eq!(mac_left[2].1.alpha(), 0, "way {way}: the Mac's bar: not lit once the panel is closed");
        // A/B Compare on (the panels closed): its button lit.
        app.set_settings_open(false);
        app.set_loading_open(false);
        app.set_sel_open(false);
        app.set_notif_open(false);
        app.set_compare(true);
        settle(&app);
        let washes = drawn_by_id(&app, "IconBtn::barwash");
        let left: Vec<_> = washes.iter().filter(|w| w.0.0 < 400.0).collect();
        assert_eq!(left.len(), 5, "way {way}, Compare on: the left group's five washes ({left:?})");
        assert_eq!(left[4].1, want, "way {way}: the lit A/B Compare button's wash ({left:?}; a dialog: {})", app.get_modal_blocking());
        // The Library: the switch's chosen half.
        app.set_compare(false);
        app.set_library_view(true);
        settle(&app);
        let thumb = drawn_by_id(&app, "ViewSwitch::thumb");
        assert_eq!(thumb.len(), 1, "way {way}: the switch's thumb ({thumb:?})");
        assert_eq!((thumb[0].1, thumb[0].2), (want, 0.0), "way {way}: the switch's chosen half, flat");
        let p = planned(&app);
        assert!(!p.iter().any(|(_, r)| same(*r, thumb[0].0)), "way {way}: no glass piece at the chosen half ({p:?})");
        if way == 2 {
            assert!(p.is_empty(), "Dark pills, the Library: no glass piece anywhere on the bar ({p:?})");
        }
    }
}

/// A NAME UNDER THE POINTER, in "Glass pills" and "Dark pills" alike. THE FILE'S NAME: the light wash, white at 15 %
/// (`Theme.hover`), on its own rounded share (the owner, 24 November 2026: "on glass pills mode there's no hover,
/// so: 1. fix the hover"; "yes for the white 15% hover"). A FOLDER'S NAME (the owner, 1 December 2026: "it only lights up
/// the dropdown part instead of the whole thing", and their pick, "just the 2 rectangular highlights"): its name's part
/// the bright one, white at 24 %, from 6 px before the name to 4 px after it, and its arrow's part the quiet one, white
/// at 10 %, the 16 px after that; the name in full ink (`Theme.text`). The active folder's name takes the same look.
///
/// FALSIFIERS (toolbar.slint): `name-hover: #10101040` in `TbRowItem` (the file's wash is #101010 at 25 %);
/// `background: rgba(255, 255, 255, 0.15);` on `TbPart`'s `bright` (the bright part is the 15 % wash); `width: 6px + root.name-end;`
/// on `namepart` (the name's part ends at the name).
#[test]
fn a_name_under_the_pointer_takes_its_look_in_both_ways() {
    let look = Color::from_argb_u8(0x26, 0xff, 0xff, 0xff);
    // white at `pct` %, within the rounding of one step of 255
    let white_at = |c: Color, pct: f32| (c.red(), c.green(), c.blue()) == (255, 255, 255) && (f32::from(c.alpha()) - pct * 2.55).abs() <= 1.0;
    for way in [1, 2] {
        let app = glass_app(way);
        let theme = app.global::<ui::Theme>();
        assert_eq!(theme.get_hover(), look, "the light wash is white at 15 %");
        row(&app, &coast(), None);
        let it = items(&app);
        assert_eq!(it.len(), 4, "way {way}: four items shown");
        let lit = |app: &ui::MainWindow| ["TbRowItem::namehover", "TbPart::bright", "TbPart::quiet"].iter().map(|id| drawn_by_id(app, id).len()).sum::<usize>();
        assert_eq!(lit(&app), 0, "way {way}: no name under the pointer yet");
        // the file's name
        let n = names(&app)[3].0;
        hover(&app, n.0 + n.2 - 3.0, n.1 + n.3 / 2.0);
        let h = drawn_by_id(&app, "TbRowItem::namehover");
        assert_eq!(h.len(), 1, "way {way}, the file's name: one wash ({h:?})");
        assert_eq!(h[0].1, look, "way {way}, the file's name: the light wash");
        assert!(same(h[0].0, (n.0 - 6.0, h[0].0.1, n.2 + 12.0, h[0].0.3)), "way {way}, the file's name: its words and 6 px each side ({:?}, {n:?})", h[0].0);
        assert_eq!(names(&app)[3].2, theme.get_text(), "way {way}, the file's name: in full ink");
        // a folder's name ("Pictures"), then the active folder's ("Coast walk": the open folder always has its "›")
        for (k, what, arrow) in [(1, "a folder's name", true), (2, "the active name", true)] {
            let n = names(&app)[k].0;
            hover(&app, n.0 + n.2 / 2.0, n.1 + n.3 / 2.0);
            assert!(drawn_by_id(&app, "TbRowItem::namehover").is_empty(), "way {way}, {what}: no single wash");
            let (b, q) = (drawn_by_id(&app, "TbPart::bright"), drawn_by_id(&app, "TbPart::quiet"));
            assert_eq!((b.len(), q.len()), (1, usize::from(arrow)), "way {way}, {what}: the name's part bright, the arrow's quiet ({b:?}, {q:?})");
            assert!(white_at(b[0].1, 24.0), "way {way}, {what}: white at 24 % ({:?})", b[0].1);
            assert!(same(b[0].0, (n.0 - 6.0, b[0].0.1, n.2 + 10.0, b[0].0.3)), "way {way}, {what}: from 6 px before the name to 4 px after it ({:?}, {n:?})", b[0].0);
            if arrow {
                assert!(white_at(q[0].1, 10.0), "way {way}, {what}: white at 10 % ({:?})", q[0].1);
                assert!(same(q[0].0, (n.0 + n.2 + 4.0, b[0].0.1, 16.0, b[0].0.3)), "way {way}, {what}: the arrow's part, 16 px, touching ({:?}, {n:?})", q[0].0);
            }
            assert_eq!(names(&app)[k].2, theme.get_text(), "way {way}, {what}: in full ink");
        }
    }
}

/// Every name of the row as drawn (the hidden measuring row's have no area), left to right: its rectangle in the window,
/// its font weight as the element sets it (0: the window's own) and its ink.
fn names(app: &ui::MainWindow) -> Vec<(R, i32, Color)> {
    use i_slint_core::items::{ComplexText, SimpleText};
    let mut v: Vec<(R, i32, Color)> = items_with_id(app, "TbRowItem::txt")
        .iter()
        .map(|item| {
            let g = item.geometry();
            let o = item.map_to_window(g.origin);
            let r = (o.x, o.y, g.width(), g.height());
            if let Some(t) = item.downcast::<ComplexText>() {
                let t = t.as_pin_ref();
                return (r, t.font_weight(), t.color().color());
            }
            let t = item.downcast::<SimpleText>().expect("a text");
            let t = t.as_pin_ref();
            (r, t.font_weight(), t.color().color())
        })
        .filter(|d| d.0.2 > 0.0 && d.0.3 > 0.0)
        .collect();
    v.sort_by(|a, b| a.0.0.partial_cmp(&b.0.0).unwrap());
    v
}

/// Every rectangle with a fill that can be seen lying within `area` (window logical px).
fn fills_within(app: &ui::MainWindow, area: R) -> Vec<(R, Color)> {
    use i_slint_core::items::{BasicBorderRectangle, BorderRectangle, Rectangle};
    fn walk(item: &ItemRc, area: R, out: &mut Vec<(R, Color)>) {
        let is_rect = item.downcast::<BorderRectangle>().is_some()
            || item.downcast::<BasicBorderRectangle>().is_some()
            || item.downcast::<Rectangle>().is_some();
        if is_rect {
            let (r, fill, _) = drawn(item);
            let inside = r.0 >= area.0 - 0.01
                && r.1 >= area.1 - 0.01
                && r.0 + r.2 <= area.0 + area.2 + 0.01
                && r.1 + r.3 <= area.1 + area.3 + 0.01;
            if inside && r.2 > 0.0 && r.3 > 0.0 && fill.alpha() != 0 {
                out.push((r, fill));
            }
        }
        let mut c = item.first_child();
        while let Some(ch) = c {
            walk(&ch, area, out);
            c = ch.next_sibling();
        }
    }
    crate::test_rig::frame(app);
    let root = i_slint_core::window::WindowInner::from_pub(app.window()).window_item_rc().expect("the window's root item");
    let mut out = Vec::new();
    walk(&root, area, &mut out);
    out
}

/// THE ACTIVE FOLDER IS ITS NAME IN SEMIBOLD, WITH NO PIECE BEHIND IT, in "Glass pills" and "Dark pills" (the owner, 24
/// November 2026: "I still found the blue folder indicator a bit distracting", and of the two sketches, "for title bar I
/// prefer option A the bolder text"): nothing with a fill lies within the active folder's item; its name is drawn at
/// weight 600 (SemiBold, the weight of the info panel's "Focus 1:1"), every other name at the window's own weight; the
/// ink is today's (Glass pills `Theme.text`, Dark pills `Theme.text-dim`); and it is spaced as every folder is: its name
/// at its item's left, the next item 25 px after its name's end (4 px, the arrow's 16 px part, 5 px).
///
/// FALSIFIERS (toolbar.slint, `TbRowItem`): the `chosen` rectangle back (`Theme.accent-title-bar` behind the active
/// name): a fill within the active folder; `font-weight: 0` on `txt` for every name: the active name regular;
/// `out property <length> next-gap: 9px;` on `TbRow` (structs.slint): the next item 29 px after the name.
#[test]
fn the_active_folder_is_its_name_in_semibold_with_no_piece() {
    for way in [1, 2] {
        let app = glass_app(way);
        let theme = app.global::<ui::Theme>();
        row(&app, &coast(), None);
        settle(&app);
        let shown = app.get_tb_row();
        let a = shown.iter().position(|i| i.active).expect("an active folder");
        assert_eq!(shown.row_data(a).unwrap().text.as_str(), "Coast walk", "way {way}: the photo's folder is active");
        let it = items(&app);
        let n = names(&app);
        assert_eq!((it.len(), n.len()), (4, 4), "way {way}: four items, four names ({it:?}, {n:?})");
        let fills = fills_within(&app, it[a]);
        assert!(fills.is_empty(), "way {way}: no piece behind the active folder's name ({fills:?})");
        for (k, name) in n.iter().enumerate() {
            let weight = if k == a { 600 } else { 0 };
            assert_eq!(name.1, weight, "way {way}: name {k}'s weight");
        }
        let ink = if way == 1 { theme.get_text() } else { theme.get_text_dim() };
        assert_eq!(n[a].2, ink, "way {way}: the active name's ink is today's");
        assert!((n[a].0.0 - it[a].0).abs() < 0.01, "way {way}: the active name stands at its item's left ({:?}, {:?})", n[a].0, it[a]);
        let end = n[a].0.0 + n[a].0.2 + 25.0;
        assert!((it[a + 1].0 - end).abs() < 0.01, "way {way}: the next item starts 25 px after the active name's end ({:?}, {end})", it[a + 1]);
    }
}

/// THE GLASS OF THE BAR'S SMALL PIECES IN "GLASS PILLS" IS OPTION D, with the numbers its card was drawn with: the tile
/// the app plans from the window's published pieces (`ShapeRow::from_pieces`, `glass_backdrop::plan`,
/// `ShapeRow::apply_title_bar`, as `glass_trial` does each frame) has no bend on any piece (rim 0.01 px, refraction 0),
/// a 4 px easing band, the lit edge at a quarter of "Full" and no shadow; the frost, the darkening, the tint at the edge
/// and the look under the pointer are the corner pills' (a piece under the pointer holds its whole hover).
///
/// FALSIFIERS: drop the `bar_glass::quiet` line from `ShapeRow::apply_title_bar` (shape_row.rs): the corner pills'
/// bend, band, half lit edge and shadow; `LIGHT: f32 = 0.125` (bar_glass.rs): "a quarter of Full".
#[test]
fn glass_pills_small_pieces_are_option_d() {
    let app = glass_app(1);
    row(&app, &coast(), None);
    let mut numbers = all(&app, "HudChip");
    numbers.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let counter = numbers[0];
    hover(&app, counter.0 + counter.2 / 2.0, counter.1 + counter.3 / 2.0);
    // The piece's look under the pointer eases in (`Theme.anim`): let it land.
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(1000));
    crate::test_rig::flush();
    let published: Vec<ui::GlassPiece> = app.global::<ui::GlassRow>().get_pieces().iter().collect();
    let shape_row = ShapeRow::from_pieces(published.iter().cloned()).expect("way A's row");
    let m = materials_for(&TrialValues::default(), 1.0, [16.0 / 255.0; 3]);
    let mut tiles = glass_backdrop::plan(&[shape_row.surface()], 1.0, &m, (4096, 4096)).expect("the row's tile");
    shape_row.apply_title_bar(&mut tiles[0], 1.0, &m);
    let (p, n) = (&tiles[0].params, tiles[0].pieces.len());
    assert_eq!(n, 8, "the three view buttons, \"where am I\", the three numbers and Back and Forward");
    for i in 0..n {
        assert_eq!(p.rims[i], bar_glass::RIM, "piece {i}: no bend");
        assert_eq!((p.rims[i].depth, p.rims[i].refraction), (0.01, 0.0), "piece {i}: the card's rim");
    }
    assert!((p.curve.width * p.depth - 4.0).abs() < 1e-5, "the easing band is 4 px ({} x {})", p.curve.width, p.depth);
    assert_eq!(p.light, 0.25, "a quarter of the lit edge");
    assert!(!p.shadow, "no shadow");
    let pills = m.pills;
    assert_eq!((p.frost, p.softness, p.tint, p.hover_look), (pills.frost, pills.softness, pills.tint, pills.hover_look), "the corner pills' frost, darkening and hover");
    assert_eq!((p.curve.floor, p.curve.shape, p.tint_floor, p.contrast, p.depth), (pills.curve.floor, pills.curve.shape, pills.tint_floor, pills.contrast, pills.depth), "the corner pills' edge values");
    let live: Vec<_> = published.iter().filter(|q| q.rect.w > 0.0 && q.rect.h > 0.0 && q.fade > 0.0).collect();
    let k = live.iter().position(|q| (q.rect.x - counter.0).abs() < 0.01 && (q.rect.w - counter.2).abs() < 0.01).expect("the counter's piece");
    assert!(p.hover[k] > 0.99, "the counter under the pointer holds its whole hover ({})", p.hover[k]);
}

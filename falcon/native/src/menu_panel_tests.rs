//! The menu shell, `MenuPanel` (ui/menu_panel.slint; the clean-up, step 1.4 a and b, 23 November 2026): where each
//! placement puts the panel, the x clamp at both edges of the window, when `placed` fires, what a press beside and inside
//! the panel does and the top fade's mount. The placements and `placed` on a probe window
//! (`tests/fixtures/menu_panel_probe.slint`, where each can be driven); the presses and the soft edges on the real Sort
//! menu (the rig). Each row names the edit that makes
//! it fail. Mounted from `glass_wire_tests.rs` (the menus' glass rows).

use i_slint_core::items::PointerEventButton;
use slint::ComponentHandle;

use crate::glass_registry::{self, GlassId};
use crate::test_rig::{backend, boot, click_button, find, flush, frame, press, rect, R};
use crate::ui;

slint::slint! {
    import { MenuPanelProbe } from "../tests/fixtures/menu_panel_probe.slint";
    import { MenuPlacement } from "../ui/menu_panel.slint";
    export { MenuPanelProbe, MenuPlacement }
}

/// The probe window's size, app px; its overlay starts `TOP` down and is `H` high.
const W: f32 = 800.0;
const TOP: f32 = 44.0;
const H: f32 = 600.0 - TOP;

/// A probe at `placement`, anchored at (`x`, `y`): x in the window, y from the overlay's top; its four rows 30 px high.
fn probe(placement: MenuPlacement, x: f32, y: f32) -> MenuPanelProbe {
    backend();
    let p = MenuPanelProbe::new().expect("the menu shell's probe");
    p.window().set_size(slint::LogicalSize::new(W, 600.0));
    p.set_placement(placement);
    p.set_anchor_x(x);
    p.set_anchor_y(y);
    flush();
    assert_eq!(p.get_top(), TOP, "the probe's overlay starts where the rows assume");
    p
}

/// The panel in the overlay (x, y from the overlay's top, width, height), read from the shell's `geo`.
fn local(p: &MenuPanelProbe) -> R {
    let g = p.get_live();
    (g.x, g.y - TOP, g.w, g.h)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// CONTEXT (the photo menus, the Language list): at the anchor, kept 8 px above the overlay's bottom, floored at its
/// top, and capped 16 px short of its height (a taller menu sits 8 px in from both ends and scrolls).
///
/// FALSIFIER: drop the 8 px margin from the context placement's y (`root.height - root.context-height`), and the
/// menu near the bottom touches the overlay's bottom edge.
#[test]
fn the_context_placement_keeps_the_menu_8_px_inside_the_overlay() {
    let p = probe(MenuPlacement::Context, 300.0, 500.0);
    let n = p.get_natural_height();
    assert!(n > 100.0, "four rows of 30 px: {n}");
    let (_, y, _, h) = local(&p);
    assert!(near(h, n) && near(y + h, H - 8.0), "near the bottom: lifted to end 8 px above it ({y}, {h}; natural {n})");
    p.set_anchor_y(-40.0);
    let (_, y, _, h) = local(&p);
    assert!(near(y, 0.0) && near(h, n), "above the top: at the top ({y}, {h})");
    p.set_anchor_y(200.0);
    let (_, y, _, h) = local(&p);
    assert!(near(y, 200.0) && near(h, n), "in the middle: at its anchor, whole ({y}, {h})");
    p.set_row_h(250.0);
    let (_, y, _, h) = local(&p);
    assert!(p.get_natural_height() > H && near(h, H - 16.0) && near(y, 8.0), "taller than the overlay: capped, 8 px in from both ends ({y}, {h})");
}

/// DROPDOWN (the Sort menu): it keeps its anchor and may reach the overlay's bottom; only a menu taller than the room
/// left is cut there (and scrolls); floored at the overlay's top.
///
/// FALSIFIER: the dropdown placement's height left uncapped (`body.preferred-height`), and the menu near the bottom
/// runs past the overlay's bottom edge.
#[test]
fn the_dropdown_placement_keeps_its_anchor_and_ends_at_the_overlays_bottom() {
    let p = probe(MenuPlacement::Dropdown, 300.0, 500.0);
    let n = p.get_natural_height();
    let (_, y, _, h) = local(&p);
    assert!(near(y, 500.0) && near(h, H - 500.0), "near the bottom: at its anchor, cut at the bottom ({y}, {h}; natural {n})");
    p.set_anchor_y(-40.0);
    let (_, y, _, h) = local(&p);
    assert!(near(y, 0.0) && near(h, n), "above the top: at the top, whole ({y}, {h})");
    p.set_anchor_y(200.0);
    let (_, y, _, h) = local(&p);
    assert!(near(y, 200.0) && near(h, n), "in the middle: at its anchor, whole ({y}, {h})");
}

/// THE X, THE SAME FOR EVERY PLACEMENT: at the anchor, kept 8 px inside the window's left and right edges.
///
/// FALSIFIER: drop the 8 px floor (`max(8px, …)`) from the panel's x, and the menu anchored left of the window leaves it.
#[test]
fn the_menu_is_kept_8_px_inside_both_edges_of_the_window() {
    for placement in [MenuPlacement::Context, MenuPlacement::Dropdown] {
        let p = probe(placement, -100.0, 200.0);
        let (x, _, w, _) = local(&p);
        assert!(near(w, 190.0) && near(x, 8.0), "{placement:?}: anchored left of the window: 8 px in ({x}, {w})");
        p.set_anchor_x(2000.0);
        let (x, _, w, _) = local(&p);
        assert!(near(x + w, W - 8.0), "{placement:?}: anchored right of the window: its right edge 8 px in ({x}, {w})");
        p.set_anchor_x(300.0);
        assert!(near(local(&p).0, 300.0), "{placement:?}: in the window: at its anchor");
    }
}

/// `placed` FIRES AT THE PANEL'S FIRST INSTANT, in the same instant the shell is made and before any change handler
/// runs, with the rectangle the panel stands at, in the window and in the overlay (the panel's own x, y, width and
/// height); the rectangle said then is the one it keeps.
///
/// FALSIFIER: drop the panel's `init => { root.placed(…) }`, and nothing is said until the first change handler runs.
#[test]
fn placed_fires_at_mount_with_the_panels_rectangle() {
    let p = probe(MenuPlacement::Context, 300.0, 200.0);
    assert_eq!(p.get_mount_n(), 0, "the second shell is not made yet");
    p.set_open(true);
    // Made as Slint makes an `if` at a frame's start (the testing API's walk of the tree), with no change handler run.
    let _ = i_slint_backend_testing::ElementHandle::find_by_element_type_name(&p, "TouchArea").count();
    assert_eq!(p.get_mount_n(), 1, "said once, as the shell is made");
    let (g, l) = (p.get_mount_geo(), p.get_mount_local());
    assert!(near(g.x, 300.0) && near(g.y, TOP + 200.0) && near(g.w, 190.0) && near(g.h, p.get_natural_height()), "in the window: {g:?}");
    assert!(l.x == g.x && near(l.y, g.y - TOP) && l.w == g.w && l.h == g.h, "and in the overlay: {l:?}");
    flush();
    let last = p.get_mount_geo();
    assert_eq!((last.x, last.y, last.w, last.h), (g.x, g.y, g.w, g.h), "the rectangle said at mount is the one it keeps");
}

/// `placed` FIRES AGAIN WHENEVER THE PANEL MOVES OR CHANGES SIZE, with its new rectangle, in the window and in the
/// overlay.
///
/// FALSIFIER: drop the shell's `changed geo` and `changed local` handlers, and a moved anchor is never said.
#[test]
fn placed_fires_again_when_the_anchor_moves() {
    let p = probe(MenuPlacement::Context, 300.0, 200.0);
    let said = |p: &MenuPanelProbe| {
        let (g, l, live) = (p.get_placed_geo(), p.get_placed_local(), p.get_live());
        assert_eq!((g.x, g.y, g.w, g.h), (live.x, live.y, live.w, live.h), "the last rectangle said is the panel's, in the window");
        assert!(l.x == live.x && near(l.y, live.y - TOP) && l.w == live.w && l.h == live.h, "and in the overlay: {l:?} in {live:?}");
    };
    said(&p);
    let n0 = p.get_placed_n();
    p.set_anchor_x(400.0);
    flush();
    assert!(p.get_placed_n() > n0, "a move in x is said");
    assert!(near(p.get_placed_local().x, 400.0));
    said(&p);
    let n1 = p.get_placed_n();
    p.set_anchor_y(100.0);
    flush();
    assert!(p.get_placed_n() > n1, "a move in y is said");
    assert!(near(p.get_placed_local().y, 100.0));
    said(&p);
    let n2 = p.get_placed_n();
    p.set_row_h(40.0);
    flush();
    assert!(p.get_placed_n() > n2, "a new height is said");
    said(&p);
}

/// The Sort menu opened under its trigger as the glass rows open it (the window 1400 x 900).
fn open_sort(app: &ui::MainWindow) {
    app.set_sort_menu_x(900.0);
    app.set_sort_menu_y(3.0);
    app.set_sort_open(true);
    frame(app);
    flush();
}

fn sort_part(app: &ui::MainWindow, part: &str) -> Vec<R> {
    find(app, &format!("MainWindow::sortmenu / MenuPanel::{part}")).iter().map(rect).collect()
}

/// A PRESS BESIDE THE MENU, OF ANY BUTTON, CLOSES IT (the shell's `dismissed`; the Sort menu sets its flag false).
///
/// FALSIFIER: the click-away's handler calls nothing (`if (e.kind == PointerEventKind.down) { }`), and the menu stays.
#[test]
fn a_press_beside_the_menu_closes_it_with_any_button() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    for button in [PointerEventButton::Left, PointerEventButton::Right, PointerEventButton::Middle] {
        open_sort(&app);
        let p = sort_part(&app, "panel")[0];
        click_button(&app, p.0 - 100.0, p.1 + 50.0, button);
        assert!(!app.get_sort_open(), "{button:?}: a press beside the menu closes it");
    }
}

/// A PRESS INSIDE THE MENU NEVER REACHES THE CLICK-AWAY: in its padding, on a row (pressed, not clicked), with any button.
///
/// FALSIFIER: draw the click-away over the panel (`away` after `panel` in the shell), and a press inside closes the menu.
#[test]
fn a_press_inside_the_menu_leaves_it_open() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    open_sort(&app);
    let p = sort_part(&app, "panel")[0];
    let pad = (p.0 + p.2 / 2.0, p.1 + 1.0); // the body's top padding, above the first row
    click_button(&app, pad.0, pad.1, PointerEventButton::Right);
    assert!(app.get_sort_open(), "a right press in the padding");
    click_button(&app, pad.0, pad.1, PointerEventButton::Left);
    assert!(app.get_sort_open(), "a left press in the padding");
    press(&app, p.0 + p.2 / 2.0, p.1 + p.3 / 2.0);
    assert!(app.get_sort_open(), "a press on a row, not yet a click");
}

/// THE TOP FADE IS MOUNTED ONLY WHILE THE PANEL SHOWS ITS GLASS: not with the new glass chosen and no slot for the
/// panel, mounted once the slot fits the panel, and never with legacy blur (the slot fitting or not).
///
/// FALSIFIER: mount the top fade whatever the glass (`if true : topfade := PanelTopFade`), and it is there without it.
#[test]
fn the_top_fade_is_mounted_only_while_the_menu_shows_its_glass() {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    open_sort(&app);
    assert_eq!(sort_part(&app, "topfade").len(), 0, "the new glass chosen, no slot: no glass, no top fade");
    let g = glass_registry::report(&app, GlassId::SortMenu).rect;
    let p = sort_part(&app, "panel")[0];
    assert!(near(g.x, p.0) && near(g.y, p.1) && near(g.w, p.2) && near(g.h, p.3), "the pushed rectangle is the panel's");
    glass_registry::set_slot(&app, GlassId::SortMenu, ui::GlassSlot { on: true, fx: g.x, fy: g.y, fw: g.w, fh: g.h, ..Default::default() });
    frame(&app);
    flush();
    assert_eq!(sort_part(&app, "topfade").len(), 1, "on its glass: the top fade");
    app.set_glass_on(false);
    frame(&app);
    flush();
    assert_eq!(sort_part(&app, "topfade").len(), 0, "legacy blur: never");
}

